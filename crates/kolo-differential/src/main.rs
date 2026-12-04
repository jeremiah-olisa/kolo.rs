#[tokio::main]
async fn main() {
    if let Err(error) = kolo_differential::run().await {
        eprintln!("kolo-differential: {error}");
        std::process::exit(1);
    }
}
