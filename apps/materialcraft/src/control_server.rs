//! Loopback JSON-lines control server (`--control <port>`): one request per line,
//! `{"id", "method", "params"}`, one reply per line. A client authenticates with the token from
//! `MATERIALCRAFT_CONTROL_TOKEN` or, when that is unset, the token kept (owner-only) in
//! `<temp>/materialcraft-control-<port>.token`. The transport, its authentication, framing,
//! connection limits and idle timeout are the framework's (`craft_automation::server`); the
//! requests reach the UI thread through `craft_automation::control::ControlChannel`.

use std::sync::mpsc::Receiver;

use craft_automation::control::ControlRequest;
use craft_automation::security::server_token;
use craft_automation::server::{self, Listening};
use craft_ui::runtime::windows::WindowHost;

/// Listen on `127.0.0.1:port` and return the requests for the UI thread with the server's handle, which stops the
/// server when dropped, so the caller keeps it for the app's life. Bind and token failures are printed and start no
/// server.
pub fn start(port: u16, ctx: egui::Context) -> Option<(Receiver<ControlRequest>, Listening)> {
    // Exactly one source: the framework refuses a token given both ways.
    let supplied = std::env::var("MATERIALCRAFT_CONTROL_TOKEN").ok().map(|token| token.trim().to_string());
    let path = std::env::temp_dir().join(format!("materialcraft-control-{port}.token"));
    let (provided, token_file) = if let Some(token) = supplied.as_deref() { (Some(token), None) } else { (None, Some(path.as_path())) };
    let token = match server_token(provided, token_file) {
        Ok(token) => token,
        Err(e) => {
            eprintln!("materialcraft: control server disabled: {}", token_refusal(&e, supplied.is_some()));
            return None;
        }
    };
    if token_file.is_some() {
        eprintln!("materialcraft: control token written to {}", path.display());
    }
    match server::listen(port, token, WindowHost::of(&ctx)) {
        Ok((requests, listening)) => {
            eprintln!("materialcraft: control server listening on {}", listening.addr);
            Some((requests, listening))
        }
        Err(e) => {
            eprintln!("materialcraft: could not start the control server: {e}");
            None
        }
    }
}

/// Why no server starts, with the way out. The framework takes only a 64-hex-digit token (its challenge handshake is
/// keyed on it), so a shorter `MATERIALCRAFT_CONTROL_TOKEN` that older versions took is refused rather than padded.
fn token_refusal(e: &dyn std::fmt::Display, supplied: bool) -> String {
    if supplied {
        format!("{e}; set MATERIALCRAFT_CONTROL_TOKEN to 64 hexadecimal characters (for example `openssl rand -hex 32`), or unset it to use the token file")
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A legacy 16-character token is refused, and the refusal says how to make one the server takes.
    #[test]
    fn a_legacy_token_is_refused_with_the_migration() {
        let e = server_token(Some("0123456789abcdef"), None).unwrap_err();
        let message = token_refusal(&e, true);
        assert!(message.contains("64 hexadecimal characters") && message.contains("openssl rand -hex 32"), "{message}");
        assert!(server_token(Some(&"0123456789abcdef".repeat(4)), None).is_ok(), "a 64-hex token starts the server");
    }
}
