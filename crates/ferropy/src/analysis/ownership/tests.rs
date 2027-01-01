use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::{format_ident, quote};
use ruff_text_size::TextSize;

use super::*;

fn range(index: u32) -> TextRange {
    TextRange::new(TextSize::new(index), TextSize::new(index + 1))
}

fn parameter() -> proc_macro2::Ident {
    format_ident!("xs")
}

fn inspect(tokens: TokenStream, reads: &Operations) -> Body {
    let tokens = TokenStream::from(TokenTree::Group(Group::new(Delimiter::Brace, tokens)));
    let tokens = Operations::formatted(tokens);
    let block = syn::parse2(quote!({ #tokens })).unwrap();
    let body = lower::function(&block, &[parameter()], reads).unwrap();
    compare_with_polonius(&body);
    body
}

fn compare_with_polonius(body: &Body) {
    let expected = solve::verify(body, &[], &[], true);
    let read_later = body.read_later();
    assert_eq!(read_later.is_some(), expected.violations.is_empty());
    for (index, read_later) in read_later.into_iter().flatten().enumerate() {
        if let Action::Use { binding, .. } = body.events[index].action {
            assert_eq!(read_later, expected.live_after(index, binding), "{index}");
        }
    }
}

#[test]
fn shares_read_operations_with_emission() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let body = inspect(quote!(let ys; ys = #read; return Ok(ys);), &reads);
    assert!(Analysis::body(&body).can_move(range(0)));
    let body = inspect(
        quote!(let ys; ys = #read; rt::println!("{}", xs); return Ok(ys);),
        &reads,
    );
    assert!(!Analysis::body(&body).can_move(range(0)));
    let body = inspect(quote!(xs = #read; return Ok(xs);), &reads);
    assert!(Analysis::body(&body).can_move(range(0)));
}

#[test]
fn retains_receiver_and_argument_borrows_until_calls_finish() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    for tokens in [
        quote!(xs.append(Value::from(#read));),
        quote!(f(&xs, #read);),
        quote!(rt::println!("{} {}", #read, xs);),
        quote!(rt::println!("{} {}", xs, #read);),
        quote!(rt::print!("{} {}", xs, #read);),
        quote!(rt::println!("{}", format!("{} {}", xs, #read));),
    ] {
        let body = inspect(tokens.clone(), &reads);
        assert!(!Analysis::body(&body).can_move(range(0)), "{tokens}");
    }
}

#[test]
fn checks_every_occurrence_of_a_duplicated_read() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let body = inspect(quote!(f(#read, #read);), &reads);
    assert!(!Analysis::body(&body).can_move(range(0)));
    let body = inspect(
        quote!(if condition { f(#read); } else { g(#read); }),
        &reads,
    );
    assert!(Analysis::body(&body).can_move(range(0)));
}

#[test]
fn follows_branch_joins_and_short_circuit_paths() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    for (tokens, moved) in [
        (
            quote!(if condition { return Ok(#read); } else { return Ok(#read); }),
            true,
        ),
        (
            quote!(if condition { f(#read); } rt::println!("{}", xs);),
            false,
        ),
        (
            quote!(if condition { f(#read); } else { rt::println!("{}", xs); }),
            true,
        ),
        (
            quote!(condition && consume(#read); rt::println!("{}", xs);),
            false,
        ),
        (quote!(condition || consume(#read);), true),
        (
            quote!(match &ys { E::A(object) => f(object, #read), E::B(_) => g(#read), }),
            true,
        ),
        (
            quote!(match &ys { E::A(_) => f(#read), E::B(_) => 1, } rt::println!("{}", xs);),
            false,
        ),
        (
            quote!(match &ys { E::A(_) => f(#read), E::B(_) => rt::println!("{}", xs), }),
            true,
        ),
    ] {
        let body = inspect(tokens.clone(), &reads);
        assert_eq!(Analysis::body(&body).can_move(range(0)), moved, "{tokens}");
    }
}

#[test]
fn follows_loop_backedges_breaks_continues_and_zero_iterations() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    for (tokens, moved) in [
        (quote!(while condition { f(#read); }), false),
        (quote!(while condition { f(#read); xs = fresh(); }), true),
        (
            quote!(while condition { f(#read); if stop { continue; } xs = fresh(); }),
            false,
        ),
        (quote!(while condition { f(#read); break; }), true),
        (
            quote!(while condition { f(#read); break; } rt::println!("{}", xs);),
            false,
        ),
        (
            quote!(for item in __ferropy_iterator!(items) { f(#read); }),
            false,
        ),
        (
            quote!(for item in __ferropy_iterator!(items) { xs = fresh(); f(#read); }),
            true,
        ),
        (
            quote!(for item in __ferropy_iterator!(items) { f(#read); xs = fresh(); } rt::println!("{}", xs);),
            true,
        ),
        (quote!(loop { loop { break; } f(#read); break; }), true),
    ] {
        let body = inspect(tokens.clone(), &reads);
        assert_eq!(Analysis::body(&body).can_move(range(0)), moved, "{tokens}");
    }
}

#[test]
fn respects_lexical_shadowing_and_branch_local_initialization() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let body = inspect(
        quote!({ let xs = fresh(); f(#read); } rt::println!("{}", xs);),
        &reads,
    );
    assert!(Analysis::body(&body).can_move(range(0)));
    let body = inspect(
        quote!(let ys; if condition { ys = #read; } else { ys = fresh(); } return Ok(ys);),
        &reads,
    );
    assert!(Analysis::body(&body).can_move(range(0)));
}

#[test]
fn moves_nothing_when_a_local_may_be_read_before_its_definition() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let body = inspect(
        quote!(let ys; if condition { ys = fresh(); } rt::println!("{}", ys); f(#read);),
        &reads,
    );
    assert!(!Analysis::body(&body).can_move(range(0)));
}

#[test]
fn expands_operations_inside_opaque_macros_without_optimizing() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let tokens = quote!(unknown!(#read););
    let block = syn::parse2(quote!({ #tokens })).unwrap();
    assert!(lower::function(&block, &[parameter()], &reads).is_none());
    let expanded = reads.finish(&[parameter()], &[], tokens, true).unwrap();
    assert_eq!(
        expanded.to_string(),
        quote!(unknown!(xs.clone());).to_string()
    );
}

#[test]
fn does_not_infer_reference_lifetimes_from_syntax() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    for tokens in [
        quote!(let alias = &xs; f(#read); use_ref(alias);),
        quote!(let alias = (&xs); f(#read); use_ref(alias);),
        quote!(let alias = { &xs }; f(#read); use_ref(alias);),
        quote!(let alias = identity(&xs); f(#read); use_ref(alias);),
        quote!(let alias = xs.as_str(); f(#read); use_ref(alias);),
        quote!(let alias; alias = &xs; f(#read); use_ref(alias);),
        quote!(let alias; alias = identity(&xs); f(#read); use_ref(alias);),
        quote!(let alias; alias = xs.as_str(); f(#read); use_ref(alias);),
        quote!(for item in &xs { f(#read); break; }),
    ] {
        let block = syn::parse2(quote!({ #tokens })).unwrap();
        assert!(
            lower::function(&block, &[parameter()], &reads).is_none(),
            "{tokens}"
        );
    }
}

fn operations(
    actions: impl IntoIterator<Item = Action>,
    objects: Vec<(usize, usize)>,
    aliases: Vec<(usize, usize)>,
) -> Body {
    let events: Vec<_> = actions
        .into_iter()
        .enumerate()
        .map(|(index, action)| Event {
            range: range(u32::try_from(index).unwrap()),
            action,
        })
        .collect();
    Body {
        edges: (1..events.len()).map(|index| (index - 1, index)).collect(),
        events,
        bindings: 3,
        parameters: vec![0, 1, 2],
        objects,
        aliases,
    }
}

fn use_(binding: usize, access: Access) -> Action {
    Action::Use {
        binding,
        access: Some(access),
        movable: false,
    }
}

#[test]
fn checks_longer_loans_against_transitive_aliases() {
    for (objects, aliases, conflict) in [
        (vec![(0, 0), (1, 0)], vec![], true),
        (vec![(0, 1), (1, 2)], vec![], false),
        (vec![(0, 1)], vec![(2, 0), (1, 2)], true),
    ] {
        let body = operations(
            [
                Action::Use {
                    binding: 0,
                    access: None,
                    movable: false,
                },
                use_(1, Access::Shared),
                use_(0, Access::Exclusive),
            ],
            objects,
            aliases,
        );
        let loan = Loan {
            binding: 0,
            access: Access::Exclusive,
            start: 0,
            end: 2,
        };
        let result = solve::verify(&body, &[loan], &[], false);
        assert_eq!(!result.violations.is_empty(), conflict);
    }
}

#[test]
fn rejects_read_borrows_across_mutation() {
    let body = operations(
        [
            use_(0, Access::Shared),
            use_(1, Access::Exclusive),
            use_(0, Access::Shared),
        ],
        vec![(0, 0), (1, 0)],
        vec![],
    );
    let loan = Loan {
        binding: 0,
        access: Access::Shared,
        start: 0,
        end: 2,
    };
    assert!(
        solve::verify(&body, &[loan], &[], false)
            .violations
            .iter()
            .any(|error| matches!(error, Violation::Borrow { .. }))
    );
}

#[test]
fn rejects_uninitialized_borrows_and_use_after_move() {
    let mut body = operations(
        [
            Action::Nop,
            Action::Define { binding: 0 },
            use_(0, Access::Shared),
        ],
        vec![(0, 0)],
        vec![],
    );
    body.parameters.clear();
    let loan = Loan {
        binding: 0,
        access: Access::Shared,
        start: 0,
        end: 2,
    };
    assert!(
        solve::verify(&body, &[loan], &[], false)
            .violations
            .iter()
            .any(|error| matches!(error, Violation::Move { .. }))
    );
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let body = inspect(quote!(consume(#read); rt::println!("{}", xs);), &reads);
    let moved = body
        .events
        .iter()
        .position(|event| matches!(event.action, Action::Use { movable: true, .. }))
        .unwrap();
    assert!(
        solve::verify(&body, &[], &[moved], false)
            .violations
            .iter()
            .any(|error| matches!(error, Violation::Move { .. }))
    );
}

#[test]
fn refuses_malformed_or_unapproved_rewrite_requests() {
    let body = operations([use_(0, Access::Shared)], vec![(0, 0)], vec![]);
    for event in [0, usize::MAX] {
        assert_eq!(
            solve::verify(&body, &[], &[event], false).violations,
            [Violation::InvalidMove { event }]
        );
    }
    let loan = Loan {
        binding: 0,
        access: Access::Shared,
        start: usize::MAX,
        end: 0,
    };
    assert_eq!(
        solve::verify(&body, &[loan], &[], false).violations,
        [Violation::InvalidLoan { loan: 0 }]
    );
}

#[test]
fn verifies_operations_inside_owned_results() {
    let mut reads = Operations::default();
    let read = reads.read(parameter(), range(0));
    let alias = format_ident!("alias");
    let returned = reads.read(alias, range(1));
    let body = inspect(
        quote! {
            let alias: PyList;
            alias = __ferropy_owned!(#read);
            xs = __ferropy_owned!(PyList::new(vec![Value::from(__ferropy_owned!(PyInt::from(7)))]));
            __ferropy_owned!(alias.append(Value::from(__ferropy_owned!(xs.get(&__ferropy_owned!(PyInt::from(0)))?.number()?))));
            return Ok(__ferropy_owned!(#returned));
        },
        &reads,
    );
    let baseline = solve::verify(&body, &body.loans(), &[], true);
    assert_eq!(baseline.violations, []);
    assert!(Analysis::body(&body).can_move(range(0)));
    assert!(Analysis::body(&body).can_move(range(1)));
}

#[test]
fn rejects_implicit_format_captures_without_an_emitter_contract() {
    for template in ["{xs}", "{} {xs}", "{xs:?}"] {
        let mut reads = Operations::default();
        let read = reads.read(parameter(), range(0));
        let tokens = quote!(consume(#read); rt::println!(#template););
        let block = syn::parse2(quote!({ #tokens })).unwrap();
        assert!(lower::function(&block, &[parameter()], &reads).is_none());
        assert!(
            reads
                .finish(&[parameter()], &[], tokens, true)
                .unwrap()
                .to_string()
                .contains("clone")
        );
    }
}

#[test]
fn shares_allocation_and_alias_facts_with_emission() {
    let mut reads = Operations::default();
    let read = reads.read(format_ident!("first"), range(0));
    let body = inspect(
        quote! {
            let first = __ferropy_allocate!(PyList::new(vec![]));
            let second = __ferropy_allocate!(PyList::new(vec![]));
            let alias = __ferropy_owned!(#read);
        },
        &reads,
    );
    assert!(body.aliases.contains(&(3, 1)));
    let first = body
        .objects
        .iter()
        .find(|&&(binding, _)| binding == 1)
        .unwrap()
        .1;
    let second = body
        .objects
        .iter()
        .find(|&&(binding, _)| binding == 2)
        .unwrap()
        .1;
    assert_ne!(first, 0);
    assert_ne!(second, 0);
    assert_ne!(first, second);
}

#[test]
fn invalidates_longer_loans_on_calls_and_rebinding() {
    for action in [Action::Effect, Action::Define { binding: 0 }] {
        let body = operations(
            [
                Action::Use {
                    binding: 0,
                    access: None,
                    movable: false,
                },
                action,
                use_(0, Access::Shared),
            ],
            vec![(0, 1)],
            vec![],
        );
        let loan = Loan {
            binding: 0,
            access: Access::Shared,
            start: 0,
            end: 2,
        };
        assert!(
            solve::verify(&body, &[loan], &[], false)
                .violations
                .iter()
                .any(|violation| matches!(violation, Violation::Borrow { .. }))
        );
    }
}

#[test]
fn treats_unknown_objects_as_aliasing_fresh_objects() {
    let body = operations(
        [
            Action::Use {
                binding: 0,
                access: None,
                movable: false,
            },
            use_(1, Access::Shared),
            use_(0, Access::Exclusive),
        ],
        vec![(0, 0), (1, 7)],
        vec![],
    );
    let loan = Loan {
        binding: 0,
        access: Access::Exclusive,
        start: 0,
        end: 2,
    };
    assert!(
        solve::verify(&body, &[loan], &[], false)
            .violations
            .iter()
            .any(|violation| matches!(violation, Violation::Borrow { .. }))
    );
}

#[test]
fn renders_borrowed_places_from_the_final_calling_convention() {
    let mut reads = Operations::default();
    let read = reads.borrow(parameter(), range(0));
    assert!(!reads.consumes(&parameter()));
    assert!(reads.same_place(&read, &quote!(xs)));
    let body = inspect(quote!(observe(&#read);), &reads);
    assert!(body.events.iter().any(|event| matches!(
        event.action,
        Action::Use {
            movable: false,
            access: Some(Access::Shared),
            ..
        }
    )));
    let result = reads
        .finish(
            &[parameter()],
            &[parameter()],
            quote!(observe(&#read);),
            true,
        )
        .unwrap();
    assert_eq!(result.to_string(), quote!(observe(&(*xs));).to_string());
}
