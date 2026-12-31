//! Reading `catalog.json` as VlyGet does.

use std::path::Path;
use vlyget_core::catalog::Catalog;
use vlyget_core::{Error, Kind, Result};

pub fn read(path: &Path) -> Result<Catalog> {
    let json = std::fs::read(path).map_err(|error| {
        Error::new(Kind::NotFound, format!("Could not read {}: {error}", path.display()), "Check the path.")
    })?;
    Catalog::read(&json).map_err(|error| Error { next: "Correct it and try again.".into(), ..error })
}

pub fn verify(path: &Path) -> Result<()> {
    let catalog = read(path)?;
    println!("{} is good. VlyGet would use it.", path.display());
    for app in &catalog.apps {
        let state = if app.blocked.is_some() { "  BLOCKED" } else { "" };
        println!("  {}  {}{state}", app.id, app.repo);
        for (version, reason) in &app.blocked_versions {
            println!("    {version} is blocked: {reason}");
        }
    }
    Ok(())
}
