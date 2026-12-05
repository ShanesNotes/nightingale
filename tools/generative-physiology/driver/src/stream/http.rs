use super::pace::{Change, Live};
use crate::TeachError;
use ng_contract::Digest;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

enum Request {
    Events,
    Pace { length: usize },
}

const BAD: &str = "400 Bad Request";
const BUSY: &str = "503 Service Unavailable";
const MAX_PACE_BYTES: usize = 64;

fn request(reader: &mut impl BufRead, address: SocketAddr) -> Result<(Request, String), &'static str> {
    let mut lines = reader.take(8192).lines();
    let first = lines.next().ok_or(BAD)?.map_err(|_| BAD)?;
    let mut words = first.split_ascii_whitespace();
    let (method, path) = (words.next(), words.next());
    if !matches!(words.next(), Some("HTTP/1.0" | "HTTP/1.1")) || words.next().is_some() {
        return Err(BAD);
    }
    let mut length = None;
    let mut host = None;
    let mut cors = String::new();
    loop {
        let line = lines.next().ok_or(BAD)?.map_err(|_| BAD)?;
        if line.is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').ok_or(BAD)?;
        if key.is_empty() || key.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(BAD);
        }
        let value = value.trim_matches([' ', '\t']);
        if key.eq_ignore_ascii_case("Content-Length") {
            if !value.bytes().all(|b| b.is_ascii_digit())
                || length.replace(value.parse::<usize>().map_err(|_| BAD)?).is_some()
            {
                return Err(BAD);
            }
        } else if key.eq_ignore_ascii_case("Transfer-Encoding") {
            return Err(BAD);
        } else if key.eq_ignore_ascii_case("Host") {
            if host.replace(value.to_owned()).is_some() {
                return Err(BAD);
            }
        } else if key.eq_ignore_ascii_case("Origin") {
            if !cors.is_empty() || !local_origin(value) {
                return Err("403 Forbidden");
            }
            cors = format!("Access-Control-Allow-Origin: {value}\r\nVary: Origin\r\n");
        }
    }
    if !local_authority(&host.ok_or(BAD)?, address) {
        return Err(BAD);
    }
    let route = match (method, path) {
        (Some("GET"), Some("/events")) if length.unwrap_or(0) == 0 => Ok(Request::Events),
        (Some("POST"), Some("/pace")) => {
            let length = length.ok_or("411 Length Required")?;
            if length > MAX_PACE_BYTES {
                return Err("413 Content Too Large");
            }
            Ok(Request::Pace { length })
        }
        (_, Some("/events" | "/pace")) => Err("405 Method Not Allowed"),
        _ => Err("404 Not Found"),
    }?;
    Ok((route, cors))
}

fn read_pace(reader: &mut impl Read, length: usize) -> Option<Change> {
    let mut body = [0; MAX_PACE_BYTES];
    let bytes = body.get_mut(..length)?;
    reader.read_exact(bytes).ok()?;
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}

fn local_authority(value: &str, address: SocketAddr) -> bool {
    value == address.to_string()
        || value.eq_ignore_ascii_case(&format!("localhost:{}", address.port()))
        || (address.port() == 80 && (value == "127.0.0.1" || value.eq_ignore_ascii_case("localhost")))
}

fn local_origin(value: &str) -> bool {
    let Some(authority) = value
        .strip_prefix("http://")
        .or_else(|| value.strip_prefix("https://"))
    else {
        return false;
    };
    let local_host =
        |host: &str| matches!(host, "127.0.0.1" | "[::1]") || host.eq_ignore_ascii_case("localhost");
    local_host(authority)
        || authority.rsplit_once(':').is_some_and(|(host, port)| {
            local_host(host) && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
        })
}

fn reply(socket: &mut TcpStream, status: &str, cors: &str, body: &str) -> io::Result<()> {
    write!(
        socket,
        "HTTP/1.1 {status}\r\n{cors}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn handle(socket: &mut TcpStream, address: SocketAddr, live: &Live) -> io::Result<()> {
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut reader = BufReader::new(&*socket);
    let (request, cors) = match request(&mut reader, address) {
        Ok(request) => request,
        Err(status) => return reply(socket, status, "", ""),
    };
    match request {
        Request::Events => {
            let Some(client) = live.subscribe() else {
                return reply(socket, BUSY, &cors, "");
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\n{cors}Content-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n"
            )?;
            socket.write_all(client.header.as_bytes())?;
            for frame in client.frames {
                socket.write_all(frame.as_bytes())?;
            }
            Ok(())
        }
        Request::Pace { length } => {
            let Some(change) = read_pace(&mut reader, length) else {
                return reply(socket, BAD, &cors, r#"{"error":"invalid pace"}"#);
            };
            match live.set_pace(change) {
                Some(clock) => reply(socket, "200 OK", &cors, &clock),
                None => reply(socket, "410 Gone", &cors, ""),
            }
        }
    }
}

fn accept(listener: TcpListener, address: SocketAddr, live: &Live) -> io::Result<()> {
    thread::scope(|workers| {
        let mut connections: Vec<(thread::ScopedJoinHandle<'_, ()>, TcpStream)> = Vec::new();
        for socket in listener.incoming() {
            if live.finished() {
                break;
            }
            let mut socket = match socket {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::ConnectionReset
                    ) =>
                {
                    continue;
                }
                other => other?,
            };
            connections.retain(|(worker, _)| !worker.is_finished());
            if connections.len() == 32 {
                socket.set_nonblocking(true)?;
                let _ = reply(&mut socket, BUSY, "", "");
                continue;
            }
            let reader = socket.try_clone()?;
            let worker = workers.spawn(move || {
                let _ = handle(&mut socket, address, live);
                let _ = socket.shutdown(Shutdown::Write);
            });
            connections.push((worker, reader));
        }
        for (_, reader) in connections {
            let _ = reader.shutdown(Shutdown::Read);
        }
        Ok(())
    })
}

pub(super) fn serve(
    port: u16,
    live: &Live,
    run: impl FnOnce() -> Result<Digest, TeachError>,
) -> Result<(), TeachError> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let address = listener.local_addr()?;
    thread::scope(|threads| {
        let server = threads.spawn(move || accept(listener, address, live));
        threads.spawn(|| live.heartbeats());
        let result = writeln!(io::stdout().lock(), "listening http://{address}")
            .map_err(TeachError::from)
            .and_then(|()| run());
        live.finish(&result);
        let _ = TcpStream::connect(address);
        server.join().expect("the listener returned")?;
        result.map(|_| ())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunSpec;
    use crate::lens::{arterial_pressure, observation_words};
    use crate::stream::{frame, observation_frame};
    use crate::teacher::ObservedRun;
    use ng_contract::ChannelSpec;
    use ng_validate::arena_body;
    use std::num::NonZeroU64;

    #[test]
    fn origins_accept_loopback_hosts_with_an_optional_decimal_port() {
        for host in ["[::1]", "127.0.0.1", "LocalHost"] {
            for scheme in ["http", "https"] {
                for port in ["", ":5173", ":65535"] {
                    let origin = format!("{scheme}://{host}{port}");
                    assert!(local_origin(&origin), "{origin}");
                }
            }
        }
        for origin in [
            "http://[::2]",
            "http://::1",
            "http://[::1",
            "http://[::1]:",
            "http://[::1]:+80",
            "http://[::1]:65536",
            "http://[::1]:80/path",
            "http://localhost.example",
            "file://localhost",
        ] {
            assert!(!local_origin(origin), "{origin}");
        }
    }

    #[test]
    fn host_matches_the_listener_port_and_ignores_dns_case() {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 5173));
        for host in [
            "localhost:5173",
            "LOCALHOST:5173",
            "LocalHost:5173",
            "127.0.0.1:5173",
        ] {
            assert!(local_authority(host, address), "{host}");
        }
        for host in ["", "LOCALHOST", "LOCALHOST:80", "localhost.example:5173"] {
            assert!(!local_authority(host, address), "{host}");
        }
        assert!(local_authority(
            "LocalHost",
            SocketAddr::from((Ipv4Addr::LOCALHOST, 80))
        ));
    }

    #[test]
    fn joining_between_collection_and_availability_streams_only_the_released_value() {
        let spec = RunSpec::parse("gp-run 1\ncore ng-solver cap-ms 10\nend-ms 1000\nvariant none\n").unwrap();
        let body = arena_body().unwrap();
        let core = spec.core().build().unwrap();
        let mut run = ObservedRun::admit(&spec, &body, core.as_ref()).unwrap();
        let delay = 41_000_003;
        run.lens = body
            .lens(
                vec![ChannelSpec::new("synthetic delayed pressure", arterial_pressure()).delayed(delay)],
                NonZeroU64::new(2_000_000_000).unwrap(),
            )
            .unwrap();
        let start = run.start.nanoseconds();
        let due = start + delay;
        let live = Live::new(
            r#""synthetic":true"#.into(),
            start,
            "unbounded".parse().unwrap(),
            false,
        );
        let early = live.subscribe().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let mut late = None;
        let mut status = String::new();
        let mut issued = Vec::new();
        let mut previous = start;
        thread::scope(|workers| {
            let live = &live;
            let result = run.observe(|time, _, rows| {
                let head = time.nanoseconds();
                live.publish_at(head, rows);
                for row in rows {
                    issued.push((
                        previous,
                        head,
                        observation_words(row),
                        observation_frame(head, row),
                    ));
                }
                if head > start && late.is_none() {
                    let mut reader = BufReader::new(TcpStream::connect(address)?);
                    reader.get_ref().set_read_timeout(Some(Duration::from_secs(5)))?;
                    write!(
                        reader.get_mut(),
                        "GET /events HTTP/1.1\r\nHost: {address}\r\n\r\n"
                    )?;
                    let (mut peer, _) = listener.accept()?;
                    workers.spawn(move || handle(&mut peer, address, live).unwrap());
                    reader.read_line(&mut status)?;
                    late = Some((head, reader));
                }
                previous = head;
                Ok(())
            });
            live.finish(&result);
            result.unwrap();
        });

        let (joined, mut late) = late.unwrap();
        assert!(start < joined && joined < due);
        let [
            (_, pending_head, pending_words, pending),
            (before, released_head, released_words, released),
        ] = issued.as_slice()
        else {
            panic!("expected one pending observation and its result: {issued:?}");
        };
        assert_eq!(*pending_head, start);
        assert_eq!(*pending_words, [0, start, due, 2, 0, 0]);
        assert!(*before < due && due <= *released_head);
        assert_eq!(released_words[..4], [0, start, due, 0]);
        assert_ne!(released_words[4], 0);
        assert_eq!(&*early.frames.recv().unwrap(), pending);
        assert_eq!(&*early.frames.recv().unwrap(), released);
        let end = early.frames.recv().unwrap();
        assert!(end.starts_with("event: end\n"));
        assert!(early.frames.recv().is_err());

        assert_eq!(status, "HTTP/1.1 200 OK\r\n");
        let mut response = String::new();
        late.read_to_string(&mut response).unwrap();
        let (headers, events) = response.split_once("\r\n\r\n").unwrap();
        assert!(
            headers
                .lines()
                .any(|line| line == "Content-Type: text/event-stream")
        );
        let header = frame(
            "header",
            &format!(r#""synthetic":true,"time_ns":"{joined}","pace":"unbounded""#),
        );
        assert_eq!(events, format!("{header}{released}{end}"));
    }
}
