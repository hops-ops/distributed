//! Export only the user surface for the bundled GraphQL contract check.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let surface = distributed_domain_commerce::distributed_client_surface();
    println!("{}", surface.manifest_json_pretty()?);
    Ok(())
}
