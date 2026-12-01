fn main() {
    println!("cargo:rerun-if-changed=ui");
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("ui/assets/brand/app-icon.ico")
            .set_manifest_file("ui/app.manifest")
            .set("ProductName", "PropertyModifier")
            .set("FileDescription", "PropertyModifier - 文件元数据修改器")
            .set("CompanyName", "PropertyModifier")
            .set("FileVersion", "1.0.0.0")
            .set("ProductVersion", "1.0.0.0")
            .set("OriginalFilename", "PropertyModifier.exe");
        resource
            .compile()
            .expect("failed to embed Windows resources");
    }
}
