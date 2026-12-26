use libt::rt;

fn main() {
    rt::println!("start");
    if let Err(error) = libt::__import__() {
        let message = error.to_string();
        let class = message.split_once(':').map_or(message.as_str(), |(class, _)| class);
        rt::println!("{class}");
    }
    let int = |n: i64| rt::PyNumber::from(rt::PyInt::from(n));
    let first = libt::tally("x").unwrap();
    let second = libt::tally(String::from("x")).unwrap();
    let next = libt::r#type(int(41), int(1)).unwrap();
    let difference = libt::r#gen(int(5), int(2)).unwrap();
    rt::println!(
        "{} {} {} {}",
        first.to_str().unwrap(),
        second.to_str().unwrap(),
        next.to_str().unwrap(),
        difference.to_str().unwrap()
    );
    // A `bool` argument reaches the copy that keeps its kind.
    let truth = || rt::PyNumber::from(true);
    rt::println!(
        "{} {} {}",
        libt::describe(truth()).unwrap(),
        libt::describe(int(7)).unwrap(),
        libt::r#type(truth(), truth()).unwrap().to_str().unwrap()
    );
    // So do a `float`, and a `bool` beside an exact `int`.
    rt::println!(
        "{} {} {}",
        libt::describe(rt::PyNumber::from(2.5)).unwrap(),
        libt::r#type(truth(), int(5)).unwrap().to_str().unwrap(),
        libt::r#type(int(4), truth()).unwrap().to_str().unwrap()
    );
    rt::println!(
        "{} {} {} {}",
        libt::describe_pair(int(1), None).unwrap(),
        libt::describe_pair(int(2), Some(int(3))).unwrap(),
        libt::describe_pair(int(4), Some(truth())).unwrap(),
        libt::describe_pair(truth(), Some(int(5))).unwrap()
    );
    rt::println!(
        "{} {} {}",
        libt::descend(int(4)).unwrap().to_str().unwrap(),
        libt::descend(truth()).unwrap().to_str().unwrap(),
        libt::descend(rt::PyNumber::from(false))
            .unwrap()
            .to_str()
            .unwrap()
    );
    for value in [None, Some(int(2)), Some(truth())] {
        let value = libt::optional(value).unwrap();
        let text = value.map_or_else(|| "None".to_owned(), |n| n.to_str().unwrap());
        rt::println!("{text}");
    }
    rt::println!(
        "{} {}",
        libt::scaled(int(2)).unwrap(),
        libt::scaled(truth()).unwrap()
    );
    let negated = libt::apply(&|n: rt::PyNumber| Ok(n.negative()), int(5)).unwrap();
    let positive = libt::apply(&|n: rt::PyNumber| Ok(n.positive()), truth()).unwrap();
    rt::println!("{} {}", negated.to_str().unwrap(), positive.to_str().unwrap());
    let positive = |n: rt::PyNumber| Ok(n.positive());
    let negative = |n: rt::PyNumber| Ok(n.negative());
    rt::println!(
        "{} {}",
        libt::relay(&positive, truth()).unwrap().to_str().unwrap(),
        libt::relay(&negative, int(2)).unwrap().to_str().unwrap()
    );
    rt::println!(
        "{} {}",
        libt::doubled(truth()).unwrap().to_str().unwrap(),
        libt::doubled(int(3)).unwrap().to_str().unwrap()
    );
    // Module state belongs to the thread that called first.
    let error = std::thread::spawn(|| libt::tally("y").map(drop))
        .join()
        .unwrap()
        .unwrap_err();
    assert!(error.to_string().starts_with("RuntimeError: "), "{error}");
}
