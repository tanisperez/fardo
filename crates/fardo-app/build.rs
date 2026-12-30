//! Embeds the Windows resources (the executable icon, `assets/fardo.rc`) into `fardo.exe`, as
//! Hórreo does. They follow the target, not the host, so a cross build from Linux gets them too.

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/fardo.rc");
        println!("cargo:rerun-if-changed=assets/fardo.ico");
        if let Err(error) =
            embed_resource::compile("assets/fardo.rc", embed_resource::NONE).manifest_optional()
        {
            panic!("failed to embed the Windows resources: {error}");
        }
    }
}
