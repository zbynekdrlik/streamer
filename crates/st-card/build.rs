//! Compiles the shaders to SPIR-V. It needs no outside tool, and a broken shader fails the build.

use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

use naga::back::spv;
use naga::valid::{Capabilities, ValidationFlags, Validator};

fn main() -> Result<(), Box<dyn Error>> {
    ["program", "page"].into_iter().try_for_each(compile)
}

fn compile(name: &str) -> Result<(), Box<dyn Error>> {
    let shader = format!("src/{name}.wgsl");
    println!("cargo::rerun-if-changed={shader}");
    let source = fs::read_to_string(shader)?;
    let module = naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::IMMEDIATES)
        .validate(&module)
        .map_err(|e| e.emit_to_string(&source))?;
    let used = [spv::Capability::Shader, spv::Capability::StorageImageExtendedFormats];
    let options = spv::Options {
        lang_version: (1, 3),
        // Nothing that `card-compute` does not turn on.
        capabilities: Some(used.into_iter().collect()),
        ..spv::Options::default()
    };
    let words = spv::write_vec(&module, &info, &options, None)?;
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    fs::write(PathBuf::from(env::var("OUT_DIR")?).join(format!("{name}.spv")), bytes)?;
    Ok(())
}
