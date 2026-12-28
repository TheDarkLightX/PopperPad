//! Web pages, fetched as Python's `urllib.request` fetches them: through the proxy that the environment names, and to
//! wherever a server sends us on.

use crate::http::{check_host, Connection, Limits, Proxy, Response, Server};
use popperpad_core::discovery::url::{unquote, unquoted_bytes, urljoin, SplitUrl};
use popperpad_core::key_file::base64;
use popperpad_core::pyrepr::repr_str;
use popperpad_core::{pytext, Error, Result};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Python's limits for being sent on: to so many places, and so often to the same one.
const MAX_PLACES: usize = 10;
const MAX_REPEATS: usize = 4;
/// All of it may take an hour. A server that needs longer only keeps the user waiting. Python has no such limit.
const WHOLE: Duration = Duration::from_secs(3_600);

/// What to fetch.
#[derive(Debug, Clone, Copy)]
pub struct Page<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    /// A server may do nothing for this long.
    pub silence: Duration,
    /// No more bytes of the page are read.
    pub limit: u64,
}

/// What fetches a page: it gives the status and the bytes.
pub type Fetch<'a> = &'a dyn Fn(&Page) -> Result<(u16, Vec<u8>)>;

/// A variable of the environment.
pub type Variable<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The status and the page. An error of the class `OSError` says that no server could be reached.
pub fn fetch(page: &Page, variable: Variable) -> Result<(u16, Vec<u8>)> {
    let limits = Limits {
        silence: page.silence,
        deadline: Instant::now() + WHOLE,
    };
    let mut url = page.url.to_owned();
    let mut visited: BTreeMap<String, usize> = BTreeMap::new();
    loop {
        let mut response = ask(&url, page, variable, limits).map_err(out_of_reach)?;
        let status = response.status;
        if (200..300).contains(&status) {
            return Ok((status, response.read(page.limit)?));
        }
        let place = matches!(status, 301 | 302 | 303 | 307 | 308)
            .then(|| response.header("location").or(response.header("uri")))
            .flatten();
        let next = match place {
            Some(place) => next_place(&url, place)?,
            None => None,
        };
        // Python counts no place before it goes to the second one.
        let is_known = |next: &String| visited.get(next).is_some_and(|times| *times >= MAX_REPEATS);
        let next = next.filter(|next| !(is_known(next) || visited.len() >= MAX_PLACES));
        let Some(next) = next else {
            return Ok((status, Vec::new()));
        };
        *visited.entry(next.clone()).or_default() += 1;
        url = next;
    }
}

/// Where a server sends us on to, or none if that is no place for us.
fn next_place(from: &str, place: &str) -> Result<Option<String>> {
    let parts = SplitUrl::new(place)?;
    if !matches!(&*parts.scheme, "" | "http" | "https" | "ftp") {
        return Ok(None);
    }
    let place = if parts.path.is_empty() && !parts.netloc.is_empty() {
        let path = "/".to_owned();
        SplitUrl { path, ..parts }
    } else {
        parts
    };
    // The text of a header has one character for each byte.
    let place = place.to_string();
    let quoted = place.chars().map(|character| {
        if character.is_ascii_graphic() {
            character.to_string()
        } else {
            format!("%{:02X}", u32::from(character))
        }
    });
    urljoin(from, &quoted.collect::<String>()).map(Some)
}

/// A server that hangs up without a word is out of reach too.
fn out_of_reach(error: Error) -> Error {
    if error.class == "RemoteDisconnected" {
        return Error::new("ConnectionResetError", error.message);
    }
    error
}

fn ask(url: &str, page: &Page, variable: Variable, limits: Limits) -> Result<Response> {
    let parts = SplitUrl::new(url)?;
    let is_https = parts.scheme == "https";
    if !is_https && parts.scheme != "http" {
        let problem = format!("there is no client for {}", parts.scheme);
        return Err(Error::new("OSError", problem));
    }
    let host = unquote(&parts.netloc);
    if host.is_empty() {
        return Err(Error::new("OSError", "no host given"));
    }
    let server = server(&host, is_https)?;
    let proxy = proxy(&parts.scheme, &host, variable)?;
    let mut target = if parts.path.is_empty() {
        "/".to_owned()
    } else {
        parts.path
    };
    if !parts.query.is_empty() {
        target = format!("{target}?{}", parts.query);
    }
    let mut headers = page.headers.to_vec();
    headers.push(("Connection", "close"));
    let connection = match &proxy {
        None => Connection::open(&server, limits)?,
        Some(proxy) if is_https => Connection::through(&server, proxy, limits)?,
        // A proxy reads a request that is not encrypted, and needs all of the address.
        Some(proxy) => {
            target = format!("http://{host}{target}");
            let authorization = proxy.authorization.as_deref();
            headers.extend(authorization.map(|value| ("Proxy-Authorization", value)));
            Connection::open(&proxy.server, limits)?
        }
    };
    connection
        .for_host(&host)
        .request("GET", &target, &headers, None)
}

/// The server in a text like `host:port`, as Python's `http.client` reads it.
fn server(host_and_port: &str, is_https: bool) -> Result<Server> {
    // All of the text goes into a header, and a number for a port may have space around it.
    check_host(host_and_port)?;
    let usual = if is_https { 443 } else { 80 };
    let bracket = host_and_port.rfind(']');
    let colon = host_and_port.rfind(':').filter(|at| Some(*at) > bracket);
    let (host, port) = match colon {
        None => (host_and_port, usual),
        Some(at) => {
            let (host, port) = (&host_and_port[..at], &host_and_port[at + 1..]);
            let number = if port.is_empty() {
                usual
            } else {
                let number = pytext::int(port).ok_or_else(|| {
                    Error::new("InvalidURL", format!("nonnumeric port: '{port}'"))
                })?;
                let problem = || Error::new("OSError", format!("there is no port {port}"));
                u16::try_from(number).map_err(|_| problem())?
            };
            (host, number)
        }
    };
    let inner = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'));
    let host = inner.unwrap_or(host).to_owned();
    Ok(Server {
        is_https,
        host,
        port,
    })
}

/// The proxy for a request, if the environment names one and does not except the host.
fn proxy(scheme: &str, host: &str, variable: Variable) -> Result<Option<Proxy>> {
    // The name in small letters comes first, and can also say that there is none.
    let given = |name: &str| {
        let value = variable(name).or_else(|| variable(&name.to_uppercase()));
        value.filter(|value| !value.is_empty())
    };
    let Some(address) = given(&format!("{scheme}_proxy")) else {
        return Ok(None);
    };
    if given("no_proxy").is_some_and(|excepted| is_excepted(host, &excepted)) {
        return Ok(None);
    }
    let after_scheme = address.split_once(':').filter(|(scheme, rest)| {
        !scheme.is_empty() && !scheme.contains('/') && rest.starts_with('/')
    });
    let (is_encrypted, authority) = match after_scheme {
        None => (false, &*address),
        Some((scheme, rest)) => {
            let authority = rest.strip_prefix("//").ok_or_else(|| {
                let shown = repr_str(&address);
                Error::value(format!("proxy URL with no authority: {shown}"))
            })?;
            let user = authority.find('@').unwrap_or(0);
            let end = authority[user..].find('/').map(|end| user + end);
            let authority = &authority[..end.unwrap_or(authority.len())];
            (scheme.eq_ignore_ascii_case("https"), authority)
        }
    };
    let (user, host_and_port) = match authority.rsplit_once('@') {
        Some((user, host)) => (user.split_once(':'), host),
        None => (None, authority),
    };
    let user = user.filter(|(user, password)| !user.is_empty() && !password.is_empty());
    let authorization = user.map(|(user, password)| {
        let both = [&unquoted_bytes(user)[..], b":", &unquoted_bytes(password)];
        format!("Basic {}", base64(&both.concat()))
    });
    // The part of an encrypted request that the proxy reads is not encrypted.
    let mut server = server(&unquote(host_and_port), scheme == "https")?;
    server.is_https = is_encrypted && scheme != "https";
    Ok(Some(Proxy {
        server,
        authorization,
    }))
}

/// Whether the value of `no_proxy` excepts a host, by its name or that of a domain it is in.
fn is_excepted(host: &str, excepted: &str) -> bool {
    if excepted == "*" {
        return true;
    }
    let host = host.to_lowercase();
    let port = host.rsplit_once(':');
    let port = port.filter(|(_, port)| port.bytes().all(|byte| byte.is_ascii_digit()));
    let without_port = port.map_or(&*host, |(name, _)| name);
    let mut names = excepted.split(',').map(pytext::strip);
    names.any(|name| {
        let name = name.trim_start_matches('.').to_lowercase();
        let is_in = |host: &str| host == name || host.ends_with(&format!(".{name}"));
        !name.is_empty() && (is_in(without_port) || is_in(&host))
    })
}
