//! Identical compiler flags and validation at build time and after an edit.
use std::io::{Error, Result, Write};
use std::process::{Command, Stdio};

fn pipe(tool: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| Error::new(e.kind(), format!("cannot run {tool}: {e}")))?;
    let written = child.stdin.take().unwrap().write_all(input);
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(Error::other(format!("{tool} failed, see diagnostics above")));
    }
    written?;
    Ok(output.stdout)
}

pub fn compile(glsl: &str) -> Result<Vec<u8>> {
    let bytes = pipe(
        "glslc",
        &["--target-env=vulkan1.1", "-fshader-stage=compute", "-o", "-", "-"],
        glsl.as_bytes(),
    )?;
    pipe("spirv-val", &["--target-env", "vulkan1.1", "-"], &bytes)?;
    Ok(bytes)
}
