use nightjar_scanner::{GitHub, advisory::Osv};
use nightjar_service::app_with_admission;

fn parse_bind_address(value: &str) -> Result<std::net::SocketAddr, String> {
    value
        .parse()
        .map_err(|_| format!("invalid NIGHTJAR_BIND_ADDR {value:?}"))
}

fn bind_address() -> Result<std::net::SocketAddr, String> {
    let raw = std::env::var("NIGHTJAR_BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    parse_bind_address(&raw)
}

fn admission_limit() -> Option<usize> {
    match std::env::var("NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR") {
        Ok(raw) => {
            let value: usize = raw
                .parse()
                .expect("NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR must be a positive integer");
            assert!(
                value > 0,
                "NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR must be greater than zero"
            );
            Some(value)
        }
        Err(std::env::VarError::NotPresent) => None,
        Err(error) => panic!("invalid NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR: {error}"),
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().json().init();
    let github = GitHub::new()?;
    let osv = Osv::new()?;
    let bind_address = bind_address().expect("invalid NIGHTJAR_BIND_ADDR");
    let listener = tokio::net::TcpListener::bind(bind_address).await?;
    tracing::info!(address = %bind_address, "service listening");
    let admission = admission_limit();
    axum::serve(listener, app_with_admission(github, osv, admission))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_bind_addresses() {
        assert_eq!(
            parse_bind_address("127.0.0.1:3000").unwrap(),
            "127.0.0.1:3000".parse().unwrap()
        );
        assert_eq!(
            parse_bind_address("0.0.0.0:3000").unwrap(),
            "0.0.0.0:3000".parse().unwrap()
        );
    }

    #[test]
    fn rejects_invalid_bind_addresses() {
        assert!(parse_bind_address("not a socket").is_err());
        assert!(parse_bind_address("").is_err());
    }
}
