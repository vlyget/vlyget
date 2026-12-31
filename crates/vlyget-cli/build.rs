//! Gives the programs their name and version, which Windows shows in Explorer and Task Manager.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    winresource::WindowsResource::new()
        .set("FileDescription", "VlyGet")
        .set("ProductName", "VlyGet")
        .compile()
        .expect("the version should compile, which needs the Windows SDK");
}
