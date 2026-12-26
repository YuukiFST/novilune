fn main() {
    println!("cargo::rerun-if-changed=assets/novilune.rc");
    println!("cargo::rerun-if-changed=assets/novilune.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if let Err(error) =
        embed_resource::compile("assets/novilune.rc", embed_resource::NONE).manifest_optional()
    {
        println!("cargo::warning=The executable has no icon: {error}");
    }
}
