fn main() {
    if std::env::var("TARGET").unwrap_or_default().contains("windows") {
        embed_resource::compile("resources/ada.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
    println!("cargo:rerun-if-changed=resources/ada.rc");
    println!("cargo:rerun-if-changed=resources/ada.ico");
}
