fn main() {
    println!("cargo:rustc-link-arg-bins=-L{}", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    for copy in ["a", "b"] {
        println!("cargo:rustc-link-arg-bin=recovery-{copy}=-T{copy}.ld");
        println!("cargo:rerun-if-changed={copy}.ld");
    }
    println!("cargo:rerun-if-changed=link.ld");
    println!("cargo:rerun-if-env-changed=RECOVERY_RESTORE_APPROVAL");
    println!("cargo:rerun-if-env-changed=RECOVERY_COPY_B_APPROVAL");
}
