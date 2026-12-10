//! アイコン（res/app.ico）と manifest（res/app.manifest）を exe に埋め込む

fn main() {
    println!("cargo:rerun-if-changed=res/resource.rc");
    println!("cargo:rerun-if-changed=res/app.ico");
    println!("cargo:rerun-if-changed=res/app.manifest");
    embed_resource::compile("res/resource.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
