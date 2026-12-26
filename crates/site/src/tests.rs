use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
};

const TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DEVICE: &str = "10000000-0000-4000-8000-000000000041";

#[test]
fn require_https_origin_without_credentials_or_path() {
    assert_eq!(
        origin("https://Books.example:443/"),
        Ok("https://books.example".into())
    );
    assert_eq!(
        origin("https://books.example:8443"),
        Ok("https://books.example:8443".into())
    );
    for bad in [
        "http://books.example",
        "https://reader:password@books.example",
        "https://books.example/api",
        "https://books.example/a/..",
        "https://books.example?session=1",
        "https://books.example#x",
        "https://books.example\\@elsewhere",
        "https:///books.example",
    ] {
        assert!(origin(bad).is_err());
    }
}

#[test]
fn only_one_secure_host_only_cookie_with_exact_path_is_accepted() {
    let line = format!("{ACCESS}={TOKEN}; Path=/api/v1; Secure; HttpOnly; Max-Age=300");
    let mut headers = HeaderMap::new();
    headers.insert(SET_COOKIE, line.parse().unwrap());
    let header = credential(&headers, ACCESS, "/api/v1").unwrap();
    assert!(header.is_sensitive());
    assert_eq!(header, format!("{ACCESS}={TOKEN}"));
    assert!(credential(&headers, REFRESH, "/api/v1/auth/refresh").is_err());
    headers.append(SET_COOKIE, line.parse().unwrap());
    assert!(credential(&headers, ACCESS, "/api/v1").is_err());

    for invalid in [
        line.replace("; Secure", ""),
        line.replace("; HttpOnly", ""),
        line.replace("/api/v1", "/"),
        line.replace("300", "0"),
        line.replace(TOKEN, "malformed"),
        format!("{line}; Domain=books.example"),
    ] {
        headers.insert(SET_COOKIE, invalid.parse().unwrap());
        assert!(credential(&headers, ACCESS, "/api/v1").is_err());
    }
}

// Loopback-only fixture exercises both the happy path and cleanup after a failed read.
// Production Site::connect only allows HTTPS and has no insecure test switch.
async fn probe(fail_items: bool) -> Result<Report> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let site = Site {
        lan: None,
        origin: origin.clone(),
        http: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap(),
        rules: Rules {
            maintenance: false,
            setup_required: false,
            web_playback: true,
            web_download: None,
            ..Rules::default()
        },
    };
    listener.set_nonblocking(true).unwrap();
    let server = thread::spawn(move || {
        let mut paths = vec!["auth/login", "items?limit=20&has_audio=true"];
        if !fail_items {
            paths.push("items/10000000-0000-4000-8000-000000000001");
        }
        paths.push("auth/logout");
        for path in paths {
            let start = std::time::Instant::now();
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            start.elapsed() < Duration::from_secs(5),
                            "missing request to {path}"
                        );
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(e) => panic!("fixture connection failed: {e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let is_post = path.starts_with("auth/");
            let method = if is_post { "POST" } else { "GET" };
            let mut start = String::new();
            reader.read_line(&mut start).unwrap();
            assert_eq!(start, format!("{method} /api/v1/{path} HTTP/1.1\r\n"));
            let mut headers = HeaderMap::new();
            for line in (&mut reader).lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                headers.append(
                    name.parse::<reqwest::header::HeaderName>().unwrap(),
                    value.trim().parse().unwrap(),
                );
            }
            assert!(!headers.contains_key("authorization"));
            assert_eq!(headers.contains_key(ORIGIN), is_post);
            if is_post {
                assert_eq!(headers[ORIGIN], origin);
            }
            let mut body = vec![
                0u8;
                headers.get("content-length").map_or(0, |v| v
                    .to_str()
                    .unwrap()
                    .parse()
                    .unwrap())
            ];
            reader.read_exact(&mut body).unwrap();

            let mut cookies = String::new();
            let (status, response) = if path == "auth/login" {
                assert!(!headers.contains_key(COOKIE));
                let login: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(login["device_id"], DEVICE);
                assert_eq!(login["transport"], "web");
                cookies = format!(
                    "Set-Cookie: {ACCESS}={TOKEN}; Path=/api/v1; Secure; HttpOnly; Max-Age=60\r\nSet-Cookie: {REFRESH}={}; Path=/api/v1/auth/refresh; Secure; HttpOnly; Max-Age=300\r\n",
                    "b".repeat(43)
                );
                (
                    "200 OK",
                    format!(
                        r#"{{"transport":"web","user_id":"10000000-0000-4000-8000-000000000063","access_expires_at":"2090-01-01T00:00:00Z","refresh_expires_at":"2090-01-15T00:00:00Z","device":{{"device_id":"{DEVICE}"}}}}"#
                    ),
                )
            } else {
                assert!(body.is_empty());
                assert_eq!(headers.get_all(COOKIE).iter().count(), 1);
                assert_eq!(headers[COOKIE], format!("{ACCESS}={TOKEN}"));
                match path {
                    "auth/logout" => ("204 No Content", String::new()),
                    _ if fail_items => ("403 Forbidden", r#"{"code":"ACCESS_DENIED","message":"sensitive"}"#.into()),
                    _ if path.starts_with("items?") => ("200 OK", r#"{"items":[{"item_id":"10000000-0000-4000-8000-000000000001"}]}"#.into()),
                    _ => ("200 OK", r#"{"item_id":"10000000-0000-4000-8000-000000000001","permissions":{"play":true,"download":false}}"#.into()),
                }
            };
            write!(stream, "HTTP/1.1 {status}\r\n{cookies}Connection: close\r\nContent-Length: {}\r\n\r\n{response}", response.len()).unwrap();
        }
    });

    let result = site
        .inspect("test", "fixture", DEVICE.parse().unwrap())
        .await;
    server.join().unwrap();
    result
}

#[tokio::test]
async fn reads_page_and_raw_permissions_then_logs_out() {
    let report = probe(false).await.unwrap();
    assert_eq!(report.page_size, 1);
    let grants = report.first_book.unwrap();
    assert!(grants.play);
    assert!(!grants.download);
}

#[tokio::test]
async fn logs_out_after_read_error_and_redacts_server_text() {
    assert_eq!(probe(true).await.err(), Some("站点拒绝访问"));
}
