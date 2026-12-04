use std::path::Path;

fn main() {
    let (schema_path, src_prefix) = if Path::new("schema/session_checkpoint.capnp").exists() {
        ("schema/session_checkpoint.capnp", "schema")
    } else {
        ("../../schema/session_checkpoint.capnp", "../../schema")
    };

    println!("cargo:rerun-if-changed={schema_path}");
    ::capnpc::CompilerCommand::new()
        .file(schema_path)
        .src_prefix(src_prefix)
        .run()
        .expect("Failed to compile session_checkpoint.capnp schema");
}
