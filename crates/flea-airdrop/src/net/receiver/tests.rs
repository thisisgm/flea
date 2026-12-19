use super::*;

fn addr(n: u16) -> Ipv6Addr {
    Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, n)
}

// spec: SEC-10
#[test]
fn a_new_connection_replaces_the_quietest_idle_one() {
    let mut slots = Slots::default();
    let keys: Vec<u64> = (1..=3).map(|n| slots.admit(addr(n), 3).unwrap()).collect();
    // The oldest is prompting; of the others, the second answered a
    // request last.
    slots.held.get_mut(&keys[0]).unwrap().busy = true;
    slots.held.get_mut(&keys[1]).unwrap().progress += Duration::from_secs(5);
    let new = slots.admit(addr(4), 3).unwrap();
    let mut left: Vec<u64> = slots.held.keys().copied().collect();
    left.sort();
    assert_eq!(left, [keys[0], keys[1], new]);
}

// spec: SEC-10
#[test]
fn busy_connections_are_never_replaced() {
    let mut slots = Slots::default();
    for n in 1..=2 {
        let key = slots.admit(addr(n), 2).unwrap();
        slots.held.get_mut(&key).unwrap().busy = true;
    }
    assert_eq!(slots.admit(addr(3), 2), None);
    assert_eq!(slots.held.len(), 2);
}

// spec: SEC-10
#[test]
fn one_address_gets_a_few_connections() {
    let mut slots = Slots::default();
    for _ in 0..MAX_PER_PEER {
        assert!(slots.admit(addr(1), 16).is_some());
    }
    assert_eq!(slots.admit(addr(1), 16), None);
    assert!(slots.admit(addr(2), 16).is_some());
}
