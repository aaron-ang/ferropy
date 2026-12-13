fn print_float(value: f64) {
    let text = format!("{value:?}");
    if let Some((mantissa, exponent)) = text.split_once('e') {
        let exponent: i32 = exponent.parse().unwrap();
        println!("{mantissa}e{exponent:+03}");
    } else if value.is_nan() {
        println!("nan");
    } else {
        println!("{text}");
    }
}
