use std::collections::{BTreeMap, BTreeSet};

use datafrog::{Iteration, Relation};
use polonius_engine::{Algorithm, AllFacts, Atom, FactTypes, Output};

use super::{Access, Action, Body, Loan, UNKNOWN_OBJECT, Violation};

macro_rules! atoms {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        struct $name(usize);

        impl From<usize> for $name {
            fn from(value: usize) -> Self { Self(value) }
        }

        impl From<$name> for usize {
            fn from(value: $name) -> Self { value.0 }
        }

        impl Atom for $name {
            fn index(self) -> usize { self.0 }
        }
    )*};
}

atoms!(Origin, LoanId, Point, Variable, Path);

#[derive(Clone, Copy, Debug)]
struct Indices;

impl FactTypes for Indices {
    type Origin = Origin;
    type Loan = LoanId;
    type Point = Point;
    type Variable = Variable;
    type Path = Path;
}

pub(super) struct Verification {
    pub(super) violations: Vec<Violation>,
    live: BTreeMap<usize, BTreeSet<usize>>,
}

impl Verification {
    pub(super) fn live_after(&self, event: usize, binding: usize) -> bool {
        self.live
            .get(&event)
            .is_some_and(|live| live.contains(&binding))
    }
}

#[derive(Clone, Copy)]
struct Points(usize);

impl Points {
    fn begin(self, event: usize) -> usize {
        event * self.0 + 1
    }

    fn issue(self, event: usize) -> usize {
        self.begin(event) + 1
    }

    fn access(self, event: usize) -> usize {
        self.after(event) - 1
    }

    fn after(self, event: usize) -> usize {
        (event + 1) * self.0
    }

    fn event(self, point: usize) -> usize {
        point.saturating_sub(1) / self.0
    }
}

fn points_to(body: &Body) -> BTreeMap<usize, BTreeSet<usize>> {
    let mut iteration = Iteration::new();
    let points_to = iteration.variable::<(usize, usize)>("points_to");
    let aliases: Relation<(usize, usize)> = body
        .aliases
        .iter()
        .map(|&(target, source)| (source, target))
        .collect();
    points_to.insert(body.objects.clone().into());
    while iteration.changed() {
        points_to.from_join(&points_to, &aliases, |_, &object, &target| (target, object));
    }
    let mut objects = BTreeMap::<_, BTreeSet<_>>::new();
    for (binding, object) in points_to.complete().elements {
        objects.entry(binding).or_default().insert(object);
    }
    objects
}

pub(super) fn verify(body: &Body, loans: &[Loan], moves: &[usize], dump: bool) -> Verification {
    let invalid = validate(body, loans, moves);
    if !invalid.is_empty() {
        return Verification {
            violations: invalid,
            live: BTreeMap::new(),
        };
    }
    let mut inputs = Inputs::new(body, loans);
    inputs.events();
    inputs.moves(moves);
    inputs.loans();
    results(
        Output::compute(&inputs.facts, Algorithm::DatafrogOpt, dump),
        inputs.points,
    )
}

fn validate(body: &Body, loans: &[Loan], moves: &[usize]) -> Vec<Violation> {
    let mut invalid = Vec::new();
    for (loan, borrowed) in loans.iter().enumerate() {
        let valid = borrowed.binding < body.bindings
            && borrowed.start <= borrowed.end
            && body.events.get(borrowed.end).is_some_and(|event| {
                matches!(event.action, Action::Use { binding, access: Some(kind), .. }
                    if binding == borrowed.binding && kind == borrowed.access)
            });
        if !valid {
            invalid.push(Violation::InvalidLoan { loan });
        }
    }
    for &event in moves {
        if !body
            .events
            .get(event)
            .is_some_and(|event| matches!(event.action, Action::Use { movable: true, .. }))
        {
            invalid.push(Violation::InvalidMove { event });
        }
    }
    invalid
}

struct Inputs<'a> {
    body: &'a Body,
    loans: &'a [Loan],
    objects: BTreeMap<usize, BTreeSet<usize>>,
    facts: AllFacts<Indices>,
    points: Points,
}

impl<'a> Inputs<'a> {
    fn new(body: &'a Body, loans: &'a [Loan]) -> Self {
        // Access precedes ownership updates; loans also need definition and issuance.
        let points = Points(if loans.is_empty() { 2 } else { 4 });
        let mut facts = AllFacts::<Indices>::default();
        for event in 0..body.events.len() {
            let begin = points.begin(event);
            facts
                .cfg_edge
                .extend((begin..points.after(event)).map(|point| (Point(point), Point(point + 1))));
        }
        if !body.events.is_empty() {
            facts.cfg_edge.push((Point(0), Point(1)));
        }
        facts.cfg_edge.extend(
            body.edges
                .iter()
                .map(|&(from, to)| (Point(points.after(from)), Point(points.begin(to)))),
        );
        for binding in 0..body.bindings {
            facts.path_is_var.push((Path(binding), Variable(binding)));
            if !body.parameters.contains(&binding) {
                facts.path_moved_at_base.push((Path(binding), Point(0)));
            }
        }
        for &binding in &body.parameters {
            facts.path_assigned_at_base.push((Path(binding), Point(0)));
        }
        Self {
            body,
            loans,
            objects: if loans.is_empty() {
                BTreeMap::new()
            } else {
                points_to(body)
            },
            facts,
            points,
        }
    }

    fn aliases(&self, left: usize, right: usize) -> bool {
        match (self.objects.get(&left), self.objects.get(&right)) {
            (Some(left), Some(right)) => {
                left.contains(&UNKNOWN_OBJECT)
                    || right.contains(&UNKNOWN_OBJECT)
                    || !left.is_disjoint(right)
            }
            _ => true,
        }
    }

    fn events(&mut self) {
        let (body, loans) = (self.body, self.loans);
        for (event, instruction) in body.events.iter().enumerate() {
            let at = Point(self.points.access(event));
            match instruction.action {
                Action::Nop => {}
                Action::Effect => {
                    self.facts
                        .loan_invalidated_at
                        .extend((0..loans.len()).map(|loan| (at, LoanId(loan))));
                }
                Action::Define { binding } => {
                    self.facts
                        .path_assigned_at_base
                        .push((Path(binding), Point(self.points.after(event))));
                    self.facts.var_defined_at.push((Variable(binding), at));
                    for (loan, borrowed) in loans.iter().enumerate() {
                        if borrowed.binding == binding {
                            self.facts.loan_invalidated_at.push((at, LoanId(loan)));
                        }
                    }
                }
                Action::Use {
                    binding,
                    access: kind,
                    ..
                } => {
                    self.facts.var_used_at.push((Variable(binding), at));
                    self.facts.path_accessed_at_base.push((Path(binding), at));
                    if let Some(kind) = kind {
                        for (loan, borrowed) in loans.iter().enumerate() {
                            if borrowed.end != event
                                && self.aliases(binding, borrowed.binding)
                                && (kind == Access::Exclusive
                                    || borrowed.access == Access::Exclusive)
                            {
                                self.facts.loan_invalidated_at.push((at, LoanId(loan)));
                            }
                        }
                    }
                }
            }
        }
    }

    fn moves(&mut self, moves: &[usize]) {
        let (body, loans) = (self.body, self.loans);
        for &event in moves {
            if let Action::Use { binding, .. } = body.events[event].action {
                let at = Point(self.points.after(event));
                self.facts.path_moved_at_base.push((Path(binding), at));
                for (loan, borrowed) in loans.iter().enumerate() {
                    if self.aliases(binding, borrowed.binding) {
                        self.facts.loan_invalidated_at.push((at, LoanId(loan)));
                    }
                }
            }
        }
    }

    fn loans(&mut self) {
        let (body, loans) = (self.body, self.loans);
        for (loan, borrowed) in loans.iter().enumerate() {
            let origin = Origin(loan);
            let id = LoanId(loan);
            let variable = Variable(body.bindings + loan);
            self.facts
                .loan_issued_at
                .push((origin, id, Point(self.points.issue(borrowed.start))));
            self.facts.path_accessed_at_base.push((
                Path(borrowed.binding),
                Point(self.points.issue(borrowed.start)),
            ));
            self.facts
                .var_defined_at
                .push((variable, Point(self.points.issue(borrowed.start) - 1)));
            self.facts
                .var_used_at
                .push((variable, Point(self.points.access(borrowed.end))));
            self.facts.use_of_var_derefs_origin.push((variable, origin));
            for (other, existing) in loans.iter().enumerate() {
                if other != loan
                    && self.aliases(borrowed.binding, existing.binding)
                    && (borrowed.access == Access::Exclusive
                        || existing.access == Access::Exclusive)
                {
                    self.facts
                        .loan_invalidated_at
                        .push((Point(self.points.issue(borrowed.start)), LoanId(other)));
                }
            }
        }
    }
}

fn results(output: Output<Indices>, points: Points) -> Verification {
    let mut violations = Vec::new();
    for (point, loans) in output.errors {
        for loan in loans {
            violations.push(Violation::Borrow {
                event: points.event(point.0),
                loan: loan.0,
            });
        }
    }
    for (point, paths) in output.move_errors {
        for path in paths {
            violations.push(Violation::Move {
                event: points.event(point.0),
                binding: path.0,
            });
        }
    }
    let live = output
        .var_live_on_entry
        .into_iter()
        .filter_map(|(point, bindings)| {
            (point.0 != 0 && point.0.is_multiple_of(points.0)).then(|| {
                (
                    points.event(point.0),
                    bindings.into_iter().map(|binding| binding.0).collect(),
                )
            })
        })
        .collect();
    Verification { violations, live }
}
