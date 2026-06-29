fn main() -> Result<(), Box<dyn std::error::Error>> {
    tonic_prost_build::compile_protos("proto/gitmirror/v1/gitmirror.proto")?;
    Ok(())
}
