//! Just enough of the Gemini protocol to make a request and read the response header.

pub const DEFAULT_PORT: u16 = 1965;
const MAX_URL: usize = 1024;
const MAX_META: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Request<'a> {
    pub host: &'a str,
    pub port: u16,
    /// What goes on the wire, CRLF included
    pub line: String,
}

#[derive(Debug)]
pub enum UrlError {
    ProtocolMissingOrIncorrect,
    MaxBytesExceeded,
    InvalidCharacters, // todo: attach which characters were detected/considered as invalid
    CouldNotParsePort(std::num::ParseIntError),
    MissingHost,
    UserInfoPresent,
}
impl<'a> Request<'a> {
    /// IPv6 literals and non-ASCII (IDN) host names are not supported yet.
    pub fn prepare(url: &'a str) -> Result<Self, UrlError> {
        let rest = url
            .strip_prefix("gemini://")
            .ok_or(UrlError::ProtocolMissingOrIncorrect)?;
        if url.len() > MAX_URL {
            return Err(UrlError::MaxBytesExceeded);
        }
        if url.contains(|c: char| c.is_control() || c == ' ' || c == '#') {
            return Err(UrlError::InvalidCharacters);
        }
        let authority_end = rest.find(|c| c == '/' || c == '?').unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_end);
        if authority.contains('@') {
            return Err(UrlError::UserInfoPresent);
        }
        if authority.contains('[') || !authority.is_ascii() {
            return Err(UrlError::InvalidCharacters);
        }
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(UrlError::CouldNotParsePort)?),
            None => (authority, DEFAULT_PORT),
        };
        if host.is_empty() {
            return Err(UrlError::MissingHost);
        }
        let slash = if tail.starts_with('/') { "" } else { "/" };
        Ok(Self {
            host,
            port,
            line: format!("gemini://{authority}{slash}{tail}\r\n"),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Header<'a> {
    pub status: u8,
    pub meta: &'a str,
    /// Offset of the first body byte
    pub len: usize,
}

#[derive(Debug)]
pub enum HeaderParseAttemptResult<'a> {
    MoreBytesNeeded,
    Valid(Header<'a>),
}
#[derive(Debug)]
pub enum HeaderParseError {
    TooManyBytes,
    MissingSpaceDelimiterBetweenStatusAndMeta,
    MissingOrIncorrectStatusCode,
    NonUtf8Characters,
}
impl Header<'_> {
    pub fn try_parse(buf: &[u8]) -> Result<HeaderParseAttemptResult<'_>, HeaderParseError> {
        use HeaderParseAttemptResult::*;
        use HeaderParseError::*;
        let end_pos = buf.windows(2).position(|w| w == b"\r\n");
        if end_pos.is_none() {
            // "NN " (status code) + meta + "\r" is the most we can have seen without finding the CRLF
            return if buf.len() <= 3 + MAX_META + 1 {
                Ok(MoreBytesNeeded)
            } else {
                Err(TooManyBytes)
            };
        };
        let end = end_pos.unwrap();
        let header_line = &buf[..end];
        let (status, meta) = match header_line {
            [a @ b'1'..=b'6', b @ b'0'..=b'9', rest @ ..] => {
                let meta = match rest {
                    [] => rest,
                    [b' ', meta @ ..] => meta,
                    _ => return Err(MissingSpaceDelimiterBetweenStatusAndMeta),
                };
                ((a - b'0') * 10 + (b - b'0'), meta)
            }
            _ => return Err(MissingOrIncorrectStatusCode),
        };
        if meta.len() > MAX_META {
            return Err(TooManyBytes);
        }
        let meta = std::str::from_utf8(meta).map_err(|_| NonUtf8Characters)?;
        Ok(Valid(Header {
            status,
            meta,
            len: end + 2,
        }))
    }
}

#[cfg(test)]
mod prepare_request_tests {
    use super::*;

    #[test]
    fn adds_missing_slash_and_default_port() {
        let r = Request::prepare("gemini://example.org").expect("failed preparing request");
        assert_eq!((r.host, r.port), ("example.org", 1965));
        assert_eq!(r.line, "gemini://example.org/\r\n");
    }
    #[test]
    fn keeps_port_path_and_query() {
        let r = Request::prepare("gemini://example.org:1966/add?milk")
            .expect("failed preparing request");
        assert_eq!((r.host, r.port), ("example.org", 1966));
        assert_eq!(r.line, "gemini://example.org:1966/add?milk\r\n");
    }
    mod rejects_bad_urls {
        use super::{Request, UrlError};
        #[test]
        fn wrong_protocol() {
            assert!(matches!(
                Request::prepare("https://a.org"),
                Err(UrlError::ProtocolMissingOrIncorrect)
            ));
        }
        #[test]
        fn missing_host() {
            assert!(matches!(
                Request::prepare("gemini://"),
                Err(UrlError::MissingHost)
            ));
        }
        #[test]
        fn user_info_present() {
            assert!(matches!(
                Request::prepare("gemini://u@a.org"),
                Err(UrlError::UserInfoPresent)
            ));
        }
        #[test]
        fn crlf_present() {
            assert!(matches!(
                Request::prepare("gemini://a.org/\r\nx"),
                Err(UrlError::InvalidCharacters)
            ));
        }
    }
}

#[cfg(test)]
mod parse_header_tests {
    use super::*;
    #[test]
    fn parses_header_and_finds_body() {
        let h = Header::try_parse(b"20 text/gemini\r\n# Hi");
        assert!(matches!(
            h,
            Ok(HeaderParseAttemptResult::Valid(Header {
                status: 20,
                meta: "text/gemini",
                len: 16
            }))
        ));
    }
    #[test]
    fn waits_for_crlf_but_not_forever() {
        assert!(matches!(
            Header::try_parse(b"20 text/ge"),
            Ok(HeaderParseAttemptResult::MoreBytesNeeded)
        ));
        assert!(matches!(
            Header::try_parse(&[b'x'; 2000]),
            Err(HeaderParseError::TooManyBytes)
        ));
    }
    #[test]
    fn rejects_garbage() {
        assert!(matches!(
            Header::try_parse(b"HTTP/1.1 200 OK\r\n"),
            Err(HeaderParseError::MissingOrIncorrectStatusCode)
        ));
        assert!(matches!(
            Header::try_parse(b"200 x\r\n"),
            Err(HeaderParseError::MissingSpaceDelimiterBetweenStatusAndMeta)
        ));
    }
}
