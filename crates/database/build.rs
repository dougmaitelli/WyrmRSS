fn main() {
    // embed_migrations! cannot tell Cargo when a new migration is added.
    println!("cargo::rerun-if-changed=../../migrations_sqlite");
    println!("cargo::rerun-if-changed=../../migrations_sqlite_server");
    #[cfg(feature = "postgres")]
    println!("cargo::rerun-if-changed=../../migrations");
}
