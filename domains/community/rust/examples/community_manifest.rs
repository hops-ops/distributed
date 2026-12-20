//! Export only the reference surface for the bundled GraphQL contract check.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let surface = distributed_domain_community::distributed_client_surface();
    println!("{}", surface.manifest_json_pretty()?);
    Ok(())
}
