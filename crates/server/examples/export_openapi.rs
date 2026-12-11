use std::io::Write;

fn main() {
    let json = boundparse_server::openapi_json();
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{json}");
}
