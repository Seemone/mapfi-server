//! Pure TXT and DNS record construction plus the per-interface address policy.
//!
//! Nothing here opens a socket, reads a clock or looks at the OS: the TXT
//! builder and the record builder are pure functions over the persisted
//! identity (`RQ-SRV-001`) and the enumerated interfaces, so the golden record
//! contract is testable without a network peer.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::net::Interface;

/// Service type every owned record hangs from (`INTERFACE.md` §2.1).
pub const SERVICE_TYPE: &str = "_mapfi-probe._tcp.local.";
/// Domain the SRV target and the A/AAAA owner carry.
pub const DOMAIN: &str = "local.";
/// Prefix of the default DNS instance name.
pub const INSTANCE_PREFIX: &str = "MapFi-";
/// Host label used when the host name reduces to nothing.
pub const FALLBACK_HOST_LABEL: &str = "mapfi-server";
/// Instance name used when the base name sanitises to nothing.
pub const FALLBACK_INSTANCE: &str = "MapFi-server";
/// Longest instance name, in bytes.
pub const INSTANCE_MAX: usize = 63;
/// Upper bound of the concatenated TXT strings, in bytes.
pub const TXT_MAX: usize = 400;
/// TTL of every owned record.
pub const TTL: u32 = 120;
/// TTL of the goodbye records.
pub const GOODBYE_TTL: u32 = 0;
/// SRV priority.
pub const SRV_PRIORITY: u16 = 0;
/// SRV weight.
pub const SRV_WEIGHT: u16 = 0;
/// First TXT string.
pub const TXT_V: &str = "v=1";
/// Third TXT string.
pub const TXT_PROTO: &str = "proto=http/1.1";
/// Highest candidate-name attempt: the base plus `-2` … `-10`.
pub const CONFLICT_ATTEMPTS: usize = 10;

/// DNS record types this delta owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordType {
    A = 1,
    Ptr = 12,
    Txt = 16,
    Aaaa = 28,
    Srv = 33,
}

impl RecordType {
    /// Numeric type as it appears on the wire.
    pub fn code(self) -> u16 {
        self as u16
    }
}

/// Record data, one variant per owned type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RData {
    A(Ipv4Addr),
    Ptr(String),
    Txt(Vec<String>),
    Aaaa(Ipv6Addr),
    Srv {
        priority: u16,
        weight: u16,
        port: u16,
        target: String,
    },
}

/// One owned record: owner name, type, TTL, cache-flush bit and RDATA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub rtype: RecordType,
    pub ttl: u32,
    pub cache_flush: bool,
    pub data: RData,
}

/// The read-only `RQ-SRV-001` identity: the persisted `server_id` and the
/// configured display name, when one was configured.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub server_id: String,
    pub name: Option<String>,
}

/// Reduces this host's name to one lowercase DNS label (`F-SMR-host-label`).
///
/// Every character outside `[a-z0-9-]` becomes `-`, runs of `-` collapse,
/// leading and trailing `-` are trimmed, the label is cut at
/// [`INSTANCE_MAX`] bytes and an empty result becomes `mapfi-server`.
pub fn host_label(raw: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in raw.chars() {
        let lowered = ch.to_ascii_lowercase();
        if lowered.is_ascii_lowercase() || lowered.is_ascii_digit() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(lowered);
            if out.len() >= INSTANCE_MAX {
                break;
            }
        } else {
            pending_dash = true;
        }
    }
    if out.is_empty() {
        FALLBACK_HOST_LABEL.to_string()
    } else {
        out
    }
}

/// Strips control characters and cuts to [`INSTANCE_MAX`] bytes on a character
/// boundary; an empty result becomes [`FALLBACK_INSTANCE`].
pub fn sanitize_instance(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let mut out = String::new();
    for ch in cleaned.chars() {
        if out.len() + ch.len_utf8() > INSTANCE_MAX {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        FALLBACK_INSTANCE.to_string()
    } else {
        out
    }
}

/// Base DNS instance name: the configured `name` when present, otherwise
/// `MapFi-` followed by the host label.
pub fn instance_name(identity: &Identity, label: &str) -> String {
    match identity.name.as_deref() {
        Some(name) if !name.is_empty() => sanitize_instance(name),
        _ => sanitize_instance(&format!("{INSTANCE_PREFIX}{label}")),
    }
}

/// Candidate name for a conflict attempt: attempt `0` is the base, attempt `1`
/// appends `-2`, and so on, re-truncating the base so the suffix still fits.
pub fn candidate_name(base: &str, attempt: usize) -> String {
    if attempt == 0 {
        return base.to_string();
    }
    let suffix = format!("-{}", attempt + 1);
    let keep = INSTANCE_MAX.saturating_sub(suffix.len());
    let mut head = String::new();
    for ch in base.chars() {
        if head.len() + ch.len_utf8() > keep {
            break;
        }
        head.push(ch);
    }
    format!("{head}{suffix}")
}

/// The TXT strings in `F-SMR-txt-order`: `v`, `id`, `proto`, then the
/// optional `name`. Nothing else is ever emitted.
pub fn build_txt(identity: &Identity, name: Option<&str>) -> Vec<String> {
    let mut strings = vec![
        TXT_V.to_string(),
        format!("id={}", identity.server_id),
        TXT_PROTO.to_string(),
    ];
    if let Some(value) = txt_name(name) {
        strings.push(format!("name={value}"));
    }
    strings
}

/// Concatenated TXT size, the value `F-SMR-txt-max` bounds.
pub fn txt_size(strings: &[String]) -> usize {
    strings.iter().map(String::len).sum()
}

/// An optional TXT `name` is emitted only when it is 1–[`INSTANCE_MAX`] bytes,
/// carries no control character and is therefore printable UTF-8.
fn txt_name(name: Option<&str>) -> Option<&str> {
    let name = name?;
    if name.is_empty() || name.len() > INSTANCE_MAX || name.chars().any(char::is_control) {
        return None;
    }
    Some(name)
}

/// Fully qualified instance name under the service type.
pub fn instance_fqdn(instance: &str) -> String {
    format!("{instance}.{SERVICE_TYPE}")
}

/// Fully qualified host name the SRV target and the A/AAAA owner carry.
pub fn host_fqdn(label: &str) -> String {
    format!("{label}.{DOMAIN}")
}

/// Applies `F-SMR-address-filter` to one enumerated interface: link-local,
/// loopback and APIPA addresses are dropped when the interface offers an
/// address of a preferred class, and kept when it offers nothing else.
pub fn eligible_addresses(iface: &Interface) -> Vec<IpAddr> {
    let mut preferred = Vec::new();
    let mut fallback = Vec::new();
    for address in &iface.addresses {
        if is_restricted(*address) {
            if !fallback.contains(address) {
                fallback.push(*address);
            }
        } else if !preferred.contains(address) {
            preferred.push(*address);
        }
    }
    if preferred.is_empty() {
        fallback
    } else {
        preferred
    }
}

fn is_restricted(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_link_local() || v4.is_unspecified(),
        IpAddr::V6(v6) => v6.is_loopback() || is_ipv6_link_local(v6) || v6.is_unspecified(),
    }
}

fn is_ipv6_link_local(address: Ipv6Addr) -> bool {
    (address.segments()[0] & 0xffc0) == 0xfe80
}

/// Builds the owned record set announced on one interface.
///
/// PTR carries cache-flush false and SRV/TXT/A/AAAA true, all at [`TTL`];
/// SRV carries the bound `port` and §2.1 priority and weight; AAAA carries no
/// scope index; and no record is emitted for a name the server does not own.
pub fn build_records(
    txt: &[String],
    instance: &str,
    label: &str,
    port: u16,
    addresses: &[IpAddr],
) -> Vec<Record> {
    let instance_name = instance_fqdn(instance);
    let host_name = host_fqdn(label);
    let mut records = vec![
        Record {
            name: SERVICE_TYPE.to_string(),
            rtype: RecordType::Ptr,
            ttl: TTL,
            cache_flush: false,
            data: RData::Ptr(instance_name.clone()),
        },
        Record {
            name: instance_name.clone(),
            rtype: RecordType::Srv,
            ttl: TTL,
            cache_flush: true,
            data: RData::Srv {
                priority: SRV_PRIORITY,
                weight: SRV_WEIGHT,
                port,
                target: host_name.clone(),
            },
        },
        Record {
            name: instance_name,
            rtype: RecordType::Txt,
            ttl: TTL,
            cache_flush: true,
            data: RData::Txt(txt.to_vec()),
        },
    ];
    for address in addresses {
        match address {
            IpAddr::V4(v4) => records.push(Record {
                name: host_name.clone(),
                rtype: RecordType::A,
                ttl: TTL,
                cache_flush: true,
                data: RData::A(*v4),
            }),
            IpAddr::V6(v6) => records.push(Record {
                name: host_name.clone(),
                rtype: RecordType::Aaaa,
                ttl: TTL,
                cache_flush: true,
                data: RData::Aaaa(*v6),
            }),
        }
    }
    records
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;

    const SERVER_ID: &str = "4f3a9c8e1d214a3bb1f0d2e6c7a59b01";

    fn identity(name: Option<&str>) -> Identity {
        Identity {
            server_id: SERVER_ID.to_string(),
            name: name.map(str::to_string),
        }
    }

    fn iface(name: &str, addresses: &[&str]) -> Interface {
        Interface {
            name: name.to_string(),
            index: 1,
            addresses: addresses
                .iter()
                .map(|value| value.parse().expect("address parses"))
                .collect(),
        }
    }

    #[test]
    fn test_T_txt_order() {
        let txt = build_txt(&identity(Some("Study NUC")), Some("Study NUC"));
        assert_eq!(
            txt,
            vec![
                "v=1".to_string(),
                format!("id={SERVER_ID}"),
                "proto=http/1.1".to_string(),
                "name=Study NUC".to_string(),
            ]
        );
        assert!(txt[1][3..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        assert_eq!(txt[1][3..].len(), 32);
        assert!(txt_size(&txt) < TXT_MAX);

        let without_name = build_txt(&identity(Some("Study NUC")), None);
        assert_eq!(without_name.len(), 3, "no key may follow an omitted name");
        assert!(without_name.iter().all(|entry| !entry.starts_with("name=")));
        assert!(txt_size(&without_name) < TXT_MAX);
    }

    #[test]
    fn test_T_identity_source() {
        let persisted = identity(Some("Study NUC"));
        let label = host_label("StudyNUC");

        let default_name = instance_name(&identity(None), &label);
        assert_eq!(default_name, "MapFi-studynuc");
        let txt = build_txt(&persisted, None);
        assert_eq!(txt[1], format!("id={SERVER_ID}"));

        let configured = instance_name(&persisted, &label);
        assert_eq!(configured, "Study NUC");
        let configured_txt = build_txt(&persisted, Some("Study NUC"));
        assert_eq!(configured_txt[1], format!("id={SERVER_ID}"));
        assert_eq!(configured_txt[3], "name=Study NUC");

        for instance in [&default_name, &configured] {
            let records = build_records(&txt, instance, &label, 8787, &[]);
            let srv = records
                .iter()
                .find(|record| record.rtype == RecordType::Srv)
                .expect("SRV is built");
            let RData::Srv { target, .. } = &srv.data else {
                panic!("SRV carries SRV data");
            };
            assert_eq!(target, "studynuc.local.");
        }

        let rebuilt_name = instance_name(&persisted, &label);
        let rebuilt_txt = build_txt(&persisted, Some("Study NUC"));
        assert_eq!(rebuilt_name, configured);
        assert_eq!(rebuilt_txt[1], configured_txt[1]);
    }

    #[test]
    fn test_T_record_shapes() {
        let txt = build_txt(&identity(None), None);
        let addresses = [
            "192.168.1.42".parse().expect("v4 address"),
            "2001:db8::42".parse().expect("v6 address"),
        ];
        let records = build_records(&txt, "MapFi-studynuc", "studynuc", 8787, &addresses);
        assert_eq!(records.len(), 5);

        for record in &records {
            assert_eq!(record.ttl, TTL);
        }
        let ptr = &records[0];
        assert_eq!(ptr.rtype, RecordType::Ptr);
        assert_eq!(ptr.name, SERVICE_TYPE);
        assert!(!ptr.cache_flush);
        assert_eq!(
            ptr.data,
            RData::Ptr(format!("MapFi-studynuc.{SERVICE_TYPE}"))
        );

        let srv = &records[1];
        assert_eq!(srv.rtype, RecordType::Srv);
        assert_eq!(srv.name, format!("MapFi-studynuc.{SERVICE_TYPE}"));
        assert!(srv.cache_flush);
        assert_eq!(
            srv.data,
            RData::Srv {
                priority: SRV_PRIORITY,
                weight: SRV_WEIGHT,
                port: 8787,
                target: "studynuc.local.".to_string(),
            }
        );

        let txt_record = &records[2];
        assert_eq!(txt_record.rtype, RecordType::Txt);
        assert!(txt_record.cache_flush);
        assert_eq!(txt_record.data, RData::Txt(txt.clone()));

        let a = &records[3];
        assert_eq!(a.rtype, RecordType::A);
        assert_eq!(a.name, "studynuc.local.");
        assert!(a.cache_flush);
        assert_eq!(a.data, RData::A(Ipv4Addr::new(192, 168, 1, 42)));

        let aaaa = &records[4];
        assert_eq!(aaaa.rtype, RecordType::Aaaa);
        assert_eq!(aaaa.name, "studynuc.local.");
        assert!(aaaa.cache_flush);
        assert_eq!(
            aaaa.data,
            RData::Aaaa("2001:db8::42".parse().expect("v6 address"))
        );

        let owned = [
            SERVICE_TYPE.to_string(),
            format!("MapFi-studynuc.{SERVICE_TYPE}"),
            "studynuc.local.".to_string(),
        ];
        for record in &records {
            assert!(
                owned.contains(&record.name),
                "foreign owner {}",
                record.name
            );
        }
    }

    #[test]
    fn test_T_srv_port() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("an ephemeral port is available");
        let port = listener.local_addr().expect("bound address").port();
        assert_ne!(port, 8787);

        let txt = build_txt(&identity(None), None);
        let records = build_records(&txt, "MapFi-studynuc", "studynuc", port, &[]);
        let srv = records
            .iter()
            .find(|record| record.rtype == RecordType::Srv)
            .expect("SRV is built");
        let RData::Srv { port: carried, .. } = &srv.data else {
            panic!("SRV carries SRV data");
        };
        assert_eq!(*carried, port);
        assert_ne!(*carried, 8787);
    }

    #[test]
    fn test_T_address_filter() {
        let mixed = iface(
            "en0",
            &["169.254.10.20", "127.0.0.1", "fe80::1", "192.168.1.42"],
        );
        assert_eq!(
            eligible_addresses(&mixed),
            vec!["192.168.1.42".parse::<IpAddr>().expect("address")]
        );

        let link_local_only = iface("awdl0", &["fe80::b43a:30ff:fec4:e1"]);
        assert_eq!(
            eligible_addresses(&link_local_only),
            vec!["fe80::b43a:30ff:fec4:e1"
                .parse::<IpAddr>()
                .expect("address")]
        );

        let loopback_only = iface("lo0", &["127.0.0.1", "::1"]);
        assert_eq!(
            eligible_addresses(&loopback_only),
            vec![
                "127.0.0.1".parse::<IpAddr>().expect("address"),
                "::1".parse::<IpAddr>().expect("address"),
            ]
        );

        let apipa_only = iface("en7", &["169.254.3.4"]);
        assert_eq!(
            eligible_addresses(&apipa_only),
            vec!["169.254.3.4".parse::<IpAddr>().expect("address")]
        );
    }

    #[test]
    fn test_T_no_spoofing() {
        let txt = build_txt(&identity(None), None);
        let first = iface("en0", &["192.168.1.42"]);
        let second = iface("en1", &["10.1.2.3"]);

        for (interface, own, other) in [
            (&first, "192.168.1.42", "10.1.2.3"),
            (&second, "10.1.2.3", "192.168.1.42"),
        ] {
            let addresses = eligible_addresses(interface);
            let records = build_records(&txt, "MapFi-studynuc", "studynuc", 8787, &addresses);
            let announced: Vec<String> = records
                .iter()
                .filter_map(|record| match &record.data {
                    RData::A(v4) => Some(v4.to_string()),
                    _ => None,
                })
                .collect();
            assert_eq!(announced, vec![own.to_string()]);
            assert!(!announced.contains(&other.to_string()));
            assert_eq!(
                records
                    .iter()
                    .filter(|record| record.rtype == RecordType::Ptr)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn test_T_instance_sanitize() {
        assert_eq!(sanitize_instance("MapFi\u{7}nuc"), "MapFinuc");
        assert_eq!(sanitize_instance("\u{1}\u{2}\u{3}"), FALLBACK_INSTANCE);

        let base = format!("{}é", "a".repeat(62));
        let truncated = sanitize_instance(&base);
        assert!(truncated.len() <= INSTANCE_MAX);
        assert_eq!(truncated.len(), 62, "a multibyte tail is not split");
        assert!(truncated.is_char_boundary(truncated.len()));

        let over_long_name = "n".repeat(64);
        assert!(txt_name(Some(&over_long_name)).is_none());
        let control_name = "bad\u{7}name";
        assert!(txt_name(Some(control_name)).is_none());
        assert!(txt_name(Some("")).is_none());
        assert_eq!(txt_name(Some("Study NUC")), Some("Study NUC"));

        let long_base = "b".repeat(63);
        let suffixed = candidate_name(&long_base, 1);
        assert!(suffixed.len() <= INSTANCE_MAX);
        assert!(suffixed.ends_with("-2"));
        assert_eq!(suffixed.len(), 63);
        assert_eq!(candidate_name("MapFi-studynuc", 0), "MapFi-studynuc");
        assert_eq!(candidate_name("MapFi-studynuc", 1), "MapFi-studynuc-2");
        assert_eq!(candidate_name("MapFi-studynuc", 9), "MapFi-studynuc-10");
    }
}
