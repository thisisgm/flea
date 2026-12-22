//! Which mDNS messages may take the native SNAP path. The daemon is handed
//! whole frames by an unprivileged caller, so each must be byte for byte a
//! message this crate encodes, about AirDrop's records and nothing else.

use std::net::Ipv6Addr;

use crate::proto::mdns::{negative_host, rtype, Message, Name, Question, RData, Record};

/// The most answers or additional records in a reply: one service's PTR,
/// SRV, TXT and AAAA, or NSEC in its place.
const MAX_RECORDS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// A receiver's four records, unasked.
    Announcement(Vec<Record>),
    /// The same four records withdrawn.
    Goodbye,
    /// Questions about AirDrop services and their hosts.
    Query,
    /// Answers to another browser's questions.
    Response,
}

impl Content {
    /// Reads a message for the link at `address`. Re-encoding must give the
    /// same bytes, which leaves no room for trailing data, odd flags or
    /// classes, or names that hide behind compression.
    pub(super) fn read(dns: &[u8], address: Ipv6Addr) -> Option<Content> {
        let message = Message::decode(dns).ok()?;
        if message.id != 0 || !message.authority.is_empty() || message.encode() != dns {
            return None;
        }
        if !message.response {
            let asks = !message.questions.is_empty()
                && message.answers.is_empty()
                && message.additional.is_empty()
                && message.questions.iter().all(may_ask);
            return asks.then_some(Content::Query);
        }
        let sizes = 1..=MAX_RECORDS;
        if !message.questions.is_empty()
            || !sizes.contains(&message.answers.len())
            || message.additional.len() > MAX_RECORDS
            || !message
                .answers
                .iter()
                .chain(&message.additional)
                .all(|record| may_answer(record, address))
        {
            return None;
        }
        if !message.additional.is_empty() || !whole_service(&message.answers) {
            return Some(Content::Response);
        }
        if message.answers.iter().all(|record| record.ttl == 0) {
            return Some(Content::Goodbye);
        }
        Some(Content::Announcement(message.answers))
    }
}

fn may_ask(question: &Question) -> bool {
    match question.qtype {
        rtype::PTR => question.name == Name::service(),
        rtype::ANY => question.name.instance_label().is_some(),
        rtype::AAAA => is_host(&question.name),
        _ => false,
    }
}

fn may_answer(record: &Record, address: Ipv6Addr) -> bool {
    match &record.data {
        RData::Ptr(target) => record.name == Name::service() && target.instance_label().is_some(),
        RData::Srv { port, target, .. } => {
            record.name.instance_label().is_some() && *port != 0 && is_host(target)
        }
        RData::Txt(_) => record.name.instance_label().is_some(),
        RData::Aaaa(addr) => is_host(&record.name) && *addr == address,
        RData::Other(data) => {
            record.rtype == rtype::NSEC
                && is_host(&record.name)
                && *data == negative_host(&record.name)
        }
    }
}

/// `<host>.local.`
fn is_host(name: &Name) -> bool {
    matches!(&name.0[..], [_, local] if local.eq_ignore_ascii_case("local"))
}

/// The PTR, SRV, TXT and AAAA of one service, in the order it's announced.
fn whole_service(records: &[Record]) -> bool {
    let [ptr, srv, txt, aaaa] = records else {
        return false;
    };
    match (&ptr.data, &srv.data, &txt.data, &aaaa.data) {
        (RData::Ptr(instance), RData::Srv { target, .. }, RData::Txt(_), RData::Aaaa(_)) => {
            srv.name == *instance && txt.name == *instance && aaaa.name == *target
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
