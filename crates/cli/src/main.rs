use clap::Parser;

#[tokio::main]
async fn main() {
    let cli = fanout_cli::cli::Cli::parse();
    if let Err(e) = fanout_cli::app::run(cli).await {
        eprintln!("Fehler: {}", e.message);
        if let Some(h) = &e.hint {
            eprintln!("Tipp: {h}");
        }
        std::process::exit(1);
    }
}
