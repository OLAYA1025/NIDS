fn main() {
    // `sqlx::migrate!` incrusta las migraciones: hay que recompilar si cambian.
    println!("cargo:rerun-if-changed=migrations");
}
