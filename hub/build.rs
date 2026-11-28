// sqlx embeds the migrations at compile time (`sqlx::migrate!`, `#[sqlx::test(migrations = …)]`); without this,
// a new migration file (e.g. one arriving through a merge) is not picked up until the code itself changes.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
