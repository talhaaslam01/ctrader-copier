//! Compiles the vendored cTrader Open API `.proto` files with a bundled `protoc`,
//! so building does not require protoc to be installed on the machine.

const PROTOS: [&str; 4] = [
    "proto/OpenApiCommonModelMessages.proto",
    "proto/OpenApiCommonMessages.proto",
    "proto/OpenApiModelMessages.proto",
    "proto/OpenApiMessages.proto",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for proto in PROTOS {
        println!("cargo:rerun-if-changed={proto}");
    }
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path()?);
    config.compile_protos(&PROTOS, &["proto/"])?;
    Ok(())
}
