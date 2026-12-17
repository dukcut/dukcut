fn main() {
    println!("cargo:rerun-if-changed=src/composer.m");
    cc::Build::new()
        .file("src/composer.m")
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .define(
            "STUDIO_TEST",
            if std::env::var_os("CARGO_FEATURE_REVIEW_SMOKE").is_some() {
                "1"
            } else {
                "0"
            },
        )
        .compile("composer");
}
