use std::env;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

use lantern_engine::{FileStorage, LanternApiMethod, StorageBackend};

fn main() -> Result<(), String> {
    let addr = env::var("LANTERN_API_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let root = env::var("LANTERN_API_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("lantern_api_data"));
    let listener =
        TcpListener::bind(&addr).map_err(|err| format!("failed to bind '{addr}': {err}"))?;
    println!("lantern-api storage example listening on http://{addr}");

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let root = root.clone();
                if let Err(err) = handle_client(stream, root) {
                    eprintln!("{err}");
                }
            }
            Err(err) => eprintln!("failed to accept connection: {err}"),
        }
    }

    Ok(())
}

fn handle_client(mut stream: TcpStream, root: PathBuf) -> Result<(), String> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 4096];
    let read = stream
        .read(&mut buffer)
        .map_err(|err| format!("failed to read request: {err}"))?;
    bytes.extend_from_slice(&buffer[..read]);

    let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
        return write_response(&mut stream, 400, b"missing headers");
    };
    let header = std::str::from_utf8(&bytes[..split])
        .map_err(|err| err.to_string())?
        .to_string();
    let content_length = header
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while bytes.len() < split + 4 + content_length {
        let read = stream
            .read(&mut buffer)
            .map_err(|err| format!("failed to read request body: {err}"))?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
    let body = &bytes[split + 4..bytes.len().min(split + 4 + content_length)];

    let Some(request_line) = header.lines().next() else {
        return write_response(&mut stream, 400, b"missing request line");
    };
    let parts = request_line.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 2 {
        return write_response(&mut stream, 400, b"bad request line");
    }
    let method = match parts[0] {
        "GET" => LanternApiMethod::Get,
        "PUT" => LanternApiMethod::Put,
        "DELETE" => LanternApiMethod::Delete,
        _ => return write_response(&mut stream, 405, b"method not allowed"),
    };
    let route = match parse_storage_route(parts[1]) {
        Ok(route) => route,
        Err(err) => return write_response(&mut stream, 400, err.as_bytes()),
    };
    let store = FileStorage::new(root.join(route.app_id));

    match (method, route.key, route.prefix) {
        (LanternApiMethod::Put, Some(key), _) => {
            store.write_bytes(&key, body)?;
            write_response(&mut stream, 204, b"")
        }
        (LanternApiMethod::Get, Some(key), _) => match store.read_bytes(&key)? {
            Some(bytes) => write_response(&mut stream, 200, &bytes),
            None => write_response(&mut stream, 404, b""),
        },
        (LanternApiMethod::Delete, Some(key), _) => {
            let deleted = store.delete(&key)?;
            write_response(&mut stream, if deleted { 204 } else { 404 }, b"")
        }
        (LanternApiMethod::Get, None, Some(prefix)) => {
            let keys = store.list_keys(&prefix)?.join("\n");
            write_response(&mut stream, 200, keys.as_bytes())
        }
        _ => write_response(&mut stream, 400, b"bad storage route"),
    }
}

struct StorageRoute {
    app_id: String,
    key: Option<String>,
    prefix: Option<String>,
}

fn parse_storage_route(target: &str) -> Result<StorageRoute, String> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = path
        .strip_prefix("/storage/")
        .ok_or_else(|| "route must start with /storage/".to_string())?;
    let mut segments = path.splitn(2, '/');
    let app_id = segments
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "storage route is missing app id".to_string())
        .and_then(url_decode)?;
    let key = segments.next().map(url_decode).transpose()?;
    let prefix = query
        .split('&')
        .find_map(|part| part.strip_prefix("prefix="))
        .map(url_decode)
        .transpose()?;
    Ok(StorageRoute {
        app_id,
        key,
        prefix,
    })
}

fn url_decode(value: &str) -> Result<String, String> {
    let mut decoded = Vec::with_capacity(value.len());
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes
                .next()
                .ok_or_else(|| "bad percent encoding".to_string())?;
            let low = bytes
                .next()
                .ok_or_else(|| "bad percent encoding".to_string())?;
            decoded.push((hex_value(high)? << 4) | hex_value(low)?);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).map_err(|err| err.to_string())
}

fn hex_value(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("bad percent encoding".to_string()),
    }
}

fn write_response(stream: &mut TcpStream, status: u16, body: &[u8]) -> Result<(), String> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(response.as_bytes())
        .and_then(|_| stream.write_all(body))
        .map_err(|err| format!("failed to write response: {err}"))
}
