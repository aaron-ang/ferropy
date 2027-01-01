use std::cell::RefCell;
use std::rc::Rc;

use crate::{Description, Function, Instance, Object, Value, WeakRef, WeakRefs};

struct Node {
    weakrefs: WeakRefs,
}

impl Instance for Node {
    const CLASS: &'static Description = {
        static CLASS: Description = Description {
            name: "Node",
            module: "__main__",
            bases: &[],
            construct: None,
            members: None,
            ..Description::PLAIN
        };
        &CLASS
    };

    fn weakrefs(&self) -> Option<&WeakRefs> {
        Some(&self.weakrefs)
    }
}

struct Slotted;

impl Instance for Slotted {
    const CLASS: &'static Description = {
        static CLASS: Description = Description {
            name: "Slotted",
            module: "__main__",
            bases: &[],
            construct: None,
            members: None,
            ..Description::PLAIN
        };
        &CLASS
    };
}

#[test]
fn weakref_tracks_lifetime_and_runs_callbacks_lifo() {
    let node = Object::new(Node {
        weakrefs: WeakRefs::default(),
    });
    let r1 = WeakRef::new(node.clone().into(), None).unwrap();
    let r2 = WeakRef::new(node.clone().into(), None).unwrap();
    assert!(r1.ptr_eq(&r2));
    assert!(r1.get().is_some());

    let log = Rc::new(RefCell::new(Vec::new()));
    let log1 = Rc::clone(&log);
    let cb1 = Function::new("cb1", move |passed| {
        let dead = passed.leading()[0].clone().weakref()?.get().is_none();
        log1.borrow_mut().push(("cb1", dead));
        Ok(Value::None)
    });
    let log2 = Rc::clone(&log);
    let cb2 = Function::new("cb2", move |passed| {
        let dead = passed.leading()[0].clone().weakref()?.get().is_none();
        log2.borrow_mut().push(("cb2", dead));
        Ok(Value::None)
    });

    let r3 = WeakRef::new(node.clone().into(), Some(cb1.into())).unwrap();
    let r4 = WeakRef::new(node.clone().into(), Some(cb2.into())).unwrap();
    assert!(!r3.ptr_eq(&r4));
    assert!(r3.equals(&r4).unwrap());

    drop(node);

    assert!(r1.get().is_none());
    assert!(r3.callback().is_none());
    assert!(!r3.equals(&r4).unwrap());
    assert!(r3.equals(&r3).unwrap());
    assert_eq!(*log.borrow(), vec![("cb2", true), ("cb1", true)]);
}

#[test]
fn dropped_weakref_skips_callback() {
    let node = Object::new(Node {
        weakrefs: WeakRefs::default(),
    });
    let called = Rc::new(RefCell::new(false));
    let flag = Rc::clone(&called);
    let cb = Function::new("cb", move |_| {
        *flag.borrow_mut() = true;
        Ok(Value::None)
    });
    let r = WeakRef::new(node.clone().into(), Some(cb.into())).unwrap();
    drop(r);
    drop(node);
    assert!(!*called.borrow());
}

#[test]
fn slotted_class_rejects_weakref() {
    let obj = Object::new(Slotted);
    let err = WeakRef::new(obj.into(), None).unwrap_err();
    assert!(err.to_string().contains("cannot create weak reference"));
}
