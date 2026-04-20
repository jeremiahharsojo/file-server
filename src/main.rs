use axum::Router;
use tower_http::services::ServeDir;
use clap::Parser;

#[derive(Parser)]
#[command(about = "Simple file server with range request support")]
struct Args {
    /// The port to stream the files on
    #[arg(short, long, default_value_t = 8008)]
    port: u16,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let addr = format!("0.0.0.0:{}", args.port);

    let app = Router::new().fallback_service(ServeDir::new("."));
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("failed to bind to {addr}: {e}"));
    println!("Streaming on {addr}");
    axum::serve(listener, app)
        .await
        .expect("server error");
}