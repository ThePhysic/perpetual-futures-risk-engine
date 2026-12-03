fn main() {
    for source in [
        "native/book.cpp",
        "../include/hpts/engine.hpp",
        "../src/engine.cpp",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    cc::Build::new()
        .cpp(true)
        .std("c++20")
        .include("../include")
        .file("native/book.cpp")
        .file("../src/engine.cpp")
        .compile("perp_book");
}
