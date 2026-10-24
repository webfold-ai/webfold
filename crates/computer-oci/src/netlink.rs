//! A minimal rtnetlink client: just what the egress plumbing needs (veth pairs, IPv4 addresses,
//! link state, a default route, link lookup and delete), with no `ip` binary and no extra crate.
//!
//! Messages are built and parsed byte by byte with explicit bounds. The kernel is the peer, not an
//! adversary, but every length is still checked because a parser that trusts a length is how
//! tools of this sort grow bugs.

use crate::error::OciError;
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::net::{
    bind, netlink::SocketAddrNetlink, recv, send, socket, sockopt, AddressFamily, RecvFlags,
    SendFlags, SocketType,
};
use std::net::Ipv4Addr;
use std::time::Duration;

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const RTM_NEWLINK: u16 = 16;
const RTM_DELLINK: u16 = 17;
const RTM_GETLINK: u16 = 18;
const RTM_NEWADDR: u16 = 20;
const RTM_NEWROUTE: u16 = 24;

const NLM_F_REQUEST: u16 = 0x1;
const NLM_F_ACK: u16 = 0x4;
const NLM_F_EXCL: u16 = 0x200;
const NLM_F_CREATE: u16 = 0x400;
const NLM_F_DUMP: u16 = 0x300;

const IFLA_IFNAME: u16 = 3;
const IFLA_LINKINFO: u16 = 18;
const IFLA_NET_NS_FD: u16 = 28;
const IFLA_INFO_KIND: u16 = 1;
const IFLA_INFO_DATA: u16 = 2;
const VETH_INFO_PEER: u16 = 1;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const RTA_OIF: u16 = 4;
const RTA_GATEWAY: u16 = 5;
const IFF_UP: u32 = 1;
const NLA_F_NESTED: u16 = 1 << 15;
const AF_INET: u8 = 2;

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

/// A message under construction.
struct Msg {
    buf: Vec<u8>,
}

impl Msg {
    fn new(kind: u16, flags: u16, seq: u32) -> Msg {
        let mut buf = Vec::with_capacity(256);
        buf.extend_from_slice(&0u32.to_ne_bytes()); // length, patched in finish()
        buf.extend_from_slice(&kind.to_ne_bytes());
        buf.extend_from_slice(&flags.to_ne_bytes());
        buf.extend_from_slice(&seq.to_ne_bytes());
        buf.extend_from_slice(&0u32.to_ne_bytes()); // port id
        Msg { buf }
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
        while !self.buf.len().is_multiple_of(4) {
            self.buf.push(0);
        }
    }

    /// `struct ifinfomsg`.
    fn ifinfo(&mut self, index: i32, flags: u32, change: u32) {
        let mut b = vec![0u8; 16];
        b[4..8].copy_from_slice(&index.to_ne_bytes());
        b[8..12].copy_from_slice(&flags.to_ne_bytes());
        b[12..16].copy_from_slice(&change.to_ne_bytes());
        self.raw(&b);
    }

    fn attr(&mut self, kind: u16, payload: &[u8]) {
        let len = 4 + payload.len();
        self.buf
            .extend_from_slice(&u16::try_from(len).unwrap_or(u16::MAX).to_ne_bytes());
        self.buf.extend_from_slice(&kind.to_ne_bytes());
        self.raw(payload);
    }

    fn attr_str(&mut self, kind: u16, s: &str) {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        self.attr(kind, &v);
    }

    /// Opens a nested attribute; returns the offset to pass to [`Msg::end_nested`].
    fn begin_nested(&mut self, kind: u16) -> usize {
        let at = self.buf.len();
        self.buf.extend_from_slice(&0u16.to_ne_bytes());
        self.buf
            .extend_from_slice(&(kind | NLA_F_NESTED).to_ne_bytes());
        at
    }

    fn end_nested(&mut self, at: usize) {
        let len = u16::try_from(self.buf.len() - at).unwrap_or(u16::MAX);
        self.buf[at..at + 2].copy_from_slice(&len.to_ne_bytes());
    }

    fn finish(mut self) -> Vec<u8> {
        let len = u32::try_from(self.buf.len()).unwrap_or(u32::MAX);
        self.buf[0..4].copy_from_slice(&len.to_ne_bytes());
        self.buf
    }
}

/// One rtnetlink socket, bound in the network namespace of the thread that created it.
pub struct Netlink {
    fd: OwnedFd,
    seq: u32,
}

impl Netlink {
    /// Opens a socket in the calling thread's network namespace.
    pub fn open() -> Result<Netlink, OciError> {
        let fd = socket(AddressFamily::NETLINK, SocketType::RAW, None)
            .map_err(|e| OciError::Net(format!("netlink socket: {e}")))?;
        bind(&fd, &SocketAddrNetlink::new(0, 0))
            .map_err(|e| OciError::Net(format!("netlink bind: {e}")))?;
        sockopt::set_socket_timeout(&fd, sockopt::Timeout::Recv, Some(Duration::from_secs(5)))
            .map_err(|e| OciError::Net(format!("netlink timeout: {e}")))?;
        Ok(Netlink { fd, seq: 1 })
    }

    fn next_seq(&mut self) -> u32 {
        self.seq = self.seq.wrapping_add(1);
        self.seq
    }

    /// Sends `msg` and waits for the kernel's acknowledgement.
    fn request(&mut self, msg: Vec<u8>, what: &str) -> Result<(), OciError> {
        send(&self.fd, &msg, SendFlags::empty())
            .map_err(|e| OciError::Net(format!("{what}: send: {e}")))?;
        let mut buf = vec![0u8; 8192];
        loop {
            let n = recv(&self.fd, &mut buf, RecvFlags::empty())
                .map_err(|e| OciError::Net(format!("{what}: recv: {e}")))?;
            for m in Parsed::new(&buf[..n.0.min(buf.len())]) {
                if m.kind == NLMSG_ERROR {
                    let code = m
                        .payload
                        .get(0..4)
                        .map(|b| i32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
                        .unwrap_or(-5);
                    return if code == 0 {
                        Ok(())
                    } else {
                        Err(OciError::Net(format!(
                            "{what}: {}",
                            std::io::Error::from_raw_os_error(-code)
                        )))
                    };
                }
            }
        }
    }

    /// Names of every link in this namespace.
    pub fn link_names(&mut self) -> Result<Vec<(u32, String)>, OciError> {
        let seq = self.next_seq();
        let mut m = Msg::new(RTM_GETLINK, NLM_F_REQUEST | NLM_F_DUMP, seq);
        m.ifinfo(0, 0, 0);
        send(&self.fd, &m.finish(), SendFlags::empty())
            .map_err(|e| OciError::Net(format!("getlink: {e}")))?;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 65536];
        loop {
            let n = recv(&self.fd, &mut buf, RecvFlags::empty())
                .map_err(|e| OciError::Net(format!("getlink: recv: {e}")))?;
            let mut done = false;
            for msg in Parsed::new(&buf[..n.0.min(buf.len())]) {
                match msg.kind {
                    NLMSG_DONE => done = true,
                    NLMSG_ERROR => return Err(OciError::Net("getlink refused".into())),
                    RTM_NEWLINK if msg.payload.len() >= 16 => {
                        let idx = i32::from_ne_bytes([
                            msg.payload[4],
                            msg.payload[5],
                            msg.payload[6],
                            msg.payload[7],
                        ]);
                        for (k, v) in Attrs::new(&msg.payload[16..]) {
                            if k == IFLA_IFNAME {
                                let name = String::from_utf8_lossy(
                                    v.split(|b| *b == 0).next().unwrap_or(&[]),
                                )
                                .into_owned();
                                out.push((u32::try_from(idx).unwrap_or(0), name));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if done {
                return Ok(out);
            }
        }
    }

    /// Interface index by name.
    pub fn index_of(&mut self, name: &str) -> Result<Option<u32>, OciError> {
        Ok(self
            .link_names()?
            .into_iter()
            .find(|(_, n)| n == name)
            .map(|(i, _)| i))
    }

    /// Creates a veth pair: `host_name` stays in this namespace, `peer_name` is created directly
    /// in the namespace referred to by `peer_netns`.
    pub fn add_veth(
        &mut self,
        host_name: &str,
        peer_name: &str,
        peer_netns: BorrowedFd<'_>,
    ) -> Result<(), OciError> {
        let seq = self.next_seq();
        let mut m = Msg::new(
            RTM_NEWLINK,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL,
            seq,
        );
        m.ifinfo(0, 0, 0);
        m.attr_str(IFLA_IFNAME, host_name);
        let linkinfo = m.begin_nested(IFLA_LINKINFO);
        m.attr_str(IFLA_INFO_KIND, "veth");
        let data = m.begin_nested(IFLA_INFO_DATA);
        let peer = m.begin_nested(VETH_INFO_PEER);
        m.ifinfo(0, 0, 0);
        m.attr_str(IFLA_IFNAME, peer_name);
        let raw = std::os::fd::AsRawFd::as_raw_fd(&peer_netns);
        m.attr(IFLA_NET_NS_FD, &(raw as u32).to_ne_bytes());
        m.end_nested(peer);
        m.end_nested(data);
        m.end_nested(linkinfo);
        self.request(m.finish(), &format!("create veth {host_name}"))
    }

    /// Adds an IPv4 address.
    pub fn add_addr(&mut self, ifindex: u32, addr: Ipv4Addr, prefix: u8) -> Result<(), OciError> {
        let seq = self.next_seq();
        let mut m = Msg::new(
            RTM_NEWADDR,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL,
            seq,
        );
        // struct ifaddrmsg
        let mut h = vec![0u8; 8];
        h[0] = AF_INET;
        h[1] = prefix;
        h[4..8].copy_from_slice(&ifindex.to_ne_bytes());
        m.raw(&h);
        m.attr(IFA_LOCAL, &addr.octets());
        m.attr(IFA_ADDRESS, &addr.octets());
        self.request(m.finish(), &format!("add address {addr}/{prefix}"))
    }

    /// Sets a link administratively up.
    pub fn set_up(&mut self, ifindex: u32) -> Result<(), OciError> {
        let seq = self.next_seq();
        let mut m = Msg::new(RTM_NEWLINK, NLM_F_REQUEST | NLM_F_ACK, seq);
        m.ifinfo(i32::try_from(ifindex).unwrap_or(0), IFF_UP, IFF_UP);
        self.request(m.finish(), "set link up")
    }

    /// Adds a default IPv4 route through `gateway` on `ifindex`.
    pub fn add_default_route(&mut self, gateway: Ipv4Addr, ifindex: u32) -> Result<(), OciError> {
        let seq = self.next_seq();
        let mut m = Msg::new(
            RTM_NEWROUTE,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL,
            seq,
        );
        // struct rtmsg: family, dst_len, src_len, tos, table, protocol, scope, type, flags(u32)
        let mut h = vec![0u8; 12];
        h[0] = AF_INET;
        h[4] = 254; // RT_TABLE_MAIN
        h[5] = 3; // RTPROT_BOOT
        h[6] = 0; // RT_SCOPE_UNIVERSE
        h[7] = 1; // RTN_UNICAST
        m.raw(&h);
        m.attr(RTA_GATEWAY, &gateway.octets());
        m.attr(RTA_OIF, &ifindex.to_ne_bytes());
        self.request(m.finish(), "add default route")
    }

    /// Deletes a link by name. Absent is success (teardown is idempotent).
    pub fn del_link(&mut self, name: &str) -> Result<(), OciError> {
        let seq = self.next_seq();
        let mut m = Msg::new(RTM_DELLINK, NLM_F_REQUEST | NLM_F_ACK, seq);
        m.ifinfo(0, 0, 0);
        m.attr_str(IFLA_IFNAME, name);
        match self.request(m.finish(), &format!("delete link {name}")) {
            Err(OciError::Net(m)) if m.contains("No such device") => Ok(()),
            other => other,
        }
    }
}

impl AsFd for Netlink {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

struct Frame<'a> {
    kind: u16,
    payload: &'a [u8],
}

/// Iterates the messages in one datagram, stopping at the first malformed length.
struct Parsed<'a> {
    rest: &'a [u8],
}

impl<'a> Parsed<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { rest: b }
    }
}

impl<'a> Iterator for Parsed<'a> {
    type Item = Frame<'a>;
    fn next(&mut self) -> Option<Frame<'a>> {
        if self.rest.len() < 16 {
            return None;
        }
        let len =
            u32::from_ne_bytes([self.rest[0], self.rest[1], self.rest[2], self.rest[3]]) as usize;
        let kind = u16::from_ne_bytes([self.rest[4], self.rest[5]]);
        if len < 16 || len > self.rest.len() {
            self.rest = &[];
            return None;
        }
        let payload = &self.rest[16..len];
        self.rest = &self.rest[align4(len).min(self.rest.len())..];
        Some(Frame { kind, payload })
    }
}

/// Iterates `(type, value)` attributes, stopping at the first malformed length.
struct Attrs<'a> {
    rest: &'a [u8],
}

impl<'a> Attrs<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { rest: b }
    }
}

impl<'a> Iterator for Attrs<'a> {
    type Item = (u16, &'a [u8]);
    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.len() < 4 {
            return None;
        }
        let len = u16::from_ne_bytes([self.rest[0], self.rest[1]]) as usize;
        let kind = u16::from_ne_bytes([self.rest[2], self.rest[3]]) & !NLA_F_NESTED;
        if len < 4 || len > self.rest.len() {
            self.rest = &[];
            return None;
        }
        let v = &self.rest[4..len];
        self.rest = &self.rest[align4(len).min(self.rest.len())..];
        Some((kind, v))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_padded_and_nested_lengths_patched() {
        let mut m = Msg::new(RTM_NEWLINK, 0, 7);
        m.ifinfo(0, 0, 0);
        let n = m.begin_nested(IFLA_LINKINFO);
        m.attr_str(IFLA_INFO_KIND, "veth"); // 5 bytes payload, padded to 8
        m.end_nested(n);
        let b = m.finish();
        assert_eq!(b.len() % 4, 0);
        assert_eq!(
            u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as usize,
            b.len()
        );
        let frame = Parsed::new(&b).next().unwrap();
        let attrs: Vec<_> = Attrs::new(&frame.payload[16..]).collect();
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].0, IFLA_LINKINFO);
        let inner: Vec<_> = Attrs::new(attrs[0].1).collect();
        assert_eq!(inner[0].0, IFLA_INFO_KIND);
        assert_eq!(&inner[0].1[..4], b"veth");
    }

    #[test]
    fn malformed_lengths_end_the_iteration_instead_of_reading_past_the_buffer() {
        let mut bad = vec![0u8; 16];
        bad[0..4].copy_from_slice(&9999u32.to_ne_bytes());
        assert!(Parsed::new(&bad).next().is_none());
        let short = [0u8, 1, 2];
        assert!(Parsed::new(&short).next().is_none());
        // An attribute claiming to be longer than the buffer, and one shorter than its header.
        assert!(Attrs::new(&[0xff, 0xff, 3, 0, 0, 0, 0, 0]).next().is_none());
        assert!(Attrs::new(&[2, 0, 3, 0]).next().is_none());
    }

    #[test]
    fn this_host_has_a_loopback_link() {
        // Read-only and needs no privilege: proves the socket, the dump and the parser agree with
        // the kernel.
        let mut nl = Netlink::open().unwrap();
        let links = nl.link_names().unwrap();
        assert!(links.iter().any(|(_, n)| n == "lo"), "{links:?}");
        assert!(nl.index_of("tc-no-such-link").unwrap().is_none());
    }
}
