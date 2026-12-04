//! Embeds Napkin's icon into the Windows executable. Other targets need nothing here.

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = Path::new("assets");
    let icon = assets.join("napkin.ico");
    let resource = assets.join("napkin.rc");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed={}", resource.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(&resource, embed_resource::ParamsIncludeDirs([assets]))
            .manifest_optional()?;
    }
    Ok(())
}
