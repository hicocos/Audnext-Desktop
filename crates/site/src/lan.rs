//! Opt-in cleartext transport for a single numeric LAN origin. Native path
//! observers publish only local addresses of active Wi-Fi/Ethernet adapters.
use super::{Client, INVALID_ORIGIN, NETWORK, Response, Result, Site, StatusCode, checked, read};
use reqwest::RequestBuilder;
use std::{
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::LazyLock,
    time::Duration,
};
use tokio::sync::watch;

pub const PAUSED: &str = "局域网连接已暂停，请在可信网络上重新确认";
const ADDRESS: &str = "HTTP 仅支持带端口的局域网私有 IP 地址";
const UNTRUSTED: &str = "请连接可信的 Wi-Fi 或有线网络，并确认明文传输风险";

#[derive(Default)]
struct Network {
    version: u64,
    addresses: Vec<IpAddr>,
}
static NETWORKS: LazyLock<watch::Sender<Network>> =
    LazyLock::new(|| watch::channel(Network::default()).0);

pub fn update(addresses: &str) {
    let addresses = addresses
        .split_ascii_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect();
    NETWORKS.send_modify(|n| {
        n.version = n.version.wrapping_add(1).max(1);
        n.addresses = addresses;
    });
}

pub fn generation() -> u64 {
    let n = NETWORKS.borrow();
    if n.addresses.is_empty() { 0 } else { n.version }
}

fn target(input: &str) -> Result<SocketAddr> {
    let s = input.strip_prefix("http://").ok_or(INVALID_ORIGIN)?;
    let raw = s.strip_suffix('/').unwrap_or(s);
    let socket = raw.parse::<SocketAddr>().map_err(|_| ADDRESS)?;
    let private = match socket.ip() {
        IpAddr::V4(v) => v.is_private(),
        IpAddr::V6(v) => v.is_unique_local() && !raw.contains('%'),
    };
    if !private || socket.port() == 0 || raw != socket.to_string() {
        return Err(ADDRESS);
    }
    Ok(socket)
}

fn source(remote: SocketAddr) -> Result<IpAddr> {
    let bind = if remote.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    // UDP connect selects a route without transmitting a packet.
    let socket = UdpSocket::bind(bind).map_err(|_| PAUSED)?;
    socket.connect(remote).map_err(|_| PAUSED)?;
    Ok(socket.local_addr().map_err(|_| PAUSED)?.ip())
}

#[derive(Clone)]
pub(crate) struct Grant {
    remote: SocketAddr,
    local: IpAddr,
    version: u64,
}
impl Grant {
    pub(crate) fn check(&self) -> Result<()> {
        if self.version == 0 || generation() != self.version || source(self.remote)? != self.local {
            return Err(PAUSED);
        }
        Ok(())
    }
    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        let mut changed = NETWORKS.subscribe();
        self.check()?;
        let (client, req) = request.build_split();
        let req = req.map_err(|_| NETWORK)?;
        let u = req.url();
        if u.scheme() != "http"
            || u.host_str()
                .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
                != Some(self.remote.ip())
            || u.port_or_known_default() != Some(self.remote.port())
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return Err(ADDRESS);
        }
        tokio::select! {
            biased;
            _ = changed.changed() => Err(PAUSED),
            result = client.execute(req) => {
                self.check()?;
                let mut response = result.map_err(super::transport_error)?;
                if response.remote_addr() != Some(self.remote) { return Err(PAUSED); }
                response.extensions_mut().insert(self.clone());
                Ok(response)
            }
        }
    }
}

impl Site {
    pub async fn connect_local(input: &str, version: u64) -> Result<Self> {
        let remote = target(input)?;
        if version == 0 || version != generation() {
            return Err(UNTRUSTED);
        }
        let local = source(remote)?;
        if !NETWORKS.borrow().addresses.contains(&local) {
            return Err(UNTRUSTED);
        }
        let grant = Grant {
            remote,
            local,
            version,
        };
        let url = reqwest::Url::parse(input).map_err(|_| ADDRESS)?;
        let origin = url.origin().ascii_serialization();
        let http = Client::builder()
            .no_proxy()
            .local_address(local)
            .pool_max_idle_per_host(0)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| NETWORK)?;
        let response = grant
            .send(http.get(format!("{origin}/api/v1/site")))
            .await?;
        let rules = read(checked(response, StatusCode::OK).await?).await?;
        grant.check()?;
        Ok(Self {
            origin,
            http,
            rules,
            lan: Some(grant),
        })
    }
    pub(super) async fn execute(&self, request: RequestBuilder) -> Result<Response> {
        if let Some(lan) = &self.lan {
            lan.send(request).await
        } else {
            request.send().await.map_err(super::transport_error)
        }
    }
    pub(super) async fn send(&self, request: RequestBuilder) -> Result<Response> {
        checked(self.execute(request).await?, StatusCode::OK).await
    }
}

impl super::Session {
    pub fn network_state(&self) -> i32 {
        match &self.site.lan {
            None => 0,
            Some(g) if g.check().is_ok() => 1,
            Some(_) => -1,
        }
    }
    pub async fn permit_network(&mut self, generation: u64) -> Result<()> {
        let grant = self.site.lan.as_mut().ok_or(INVALID_ORIGIN)?;
        if generation == 0 {
            grant.version = 0;
        } else {
            self.site =
                Site::connect_local(&format!("http://{}", grant.remote), generation).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_numeric_private_origins_only() {
        for good in [
            "10.0.0.2:80",
            "172.31.1.2:81",
            "192.168.4.8:8899",
            "[fd25::1]:80/",
        ] {
            assert!(target(&format!("http://{good}")).is_ok());
        }
        for bad in [
            "127.0.0.1:80",
            "192.168.1.1",
            "example.org:80",
            "172.32.0.1:80",
            "192.168.1.1:0",
            "0xc0a80001:80",
            "192.168.1.1:80/x",
            "[::1]:80",
            "169.254.169.254:80",
            "10.11.1.1:80@10.11.1.1:80",
            "[::ffff:192.168.2.1]:80",
        ] {
            assert!(target(&format!("http://{bad}")).is_err());
        }
    }
}
