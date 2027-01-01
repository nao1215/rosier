//! Local library administration before any network service starts.
use std::path::Path;

use anyhow::{Result, bail};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(command) = args.next() else {
        println!("rosier-server {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    };
    let path = args.next();
    let db = match (command.to_str(), path.as_deref().map(Path::new), args.next()) {
        (Some("info"), Some(path), None) => rosier_store::open_read_only(path)?,
        (Some("init"), Some(path), None) => rosier_store::initialize(path)?,
        (Some("migrate"), Some(path), None) => rosier_store::open(path)?,
        _ => bail!("Usage: rosier-server <info|init|migrate> DATABASE"),
    };
    println!("resolved_database={}", db.database_path().display());
    match db.library_id() {
        Some(id) => println!("library_id={id}"),
        None => println!("library_id=unassigned"),
    }
    let snapshot = db.transaction()?;
    for (name, rows) in rosier_store::counts(&snapshot)? {
        println!("{name}={rows}");
    }
    Ok(())
}
