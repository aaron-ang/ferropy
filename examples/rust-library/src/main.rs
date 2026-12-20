use anyhow::Result;

fn main() -> Result<()> {
    let tax = finance::calculate_tax(125.0.into(), 0.2.into())?;
    let eligible = finance::eligible(125.0.into())?;
    println!("Tax: {tax}");
    println!("Eligible: {}", if eligible { "yes" } else { "no" });
    Ok(())
}
