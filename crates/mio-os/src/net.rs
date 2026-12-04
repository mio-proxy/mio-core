use std::net::TcpListener;

const MAX_SEQUENTIAL_PROBE_COUNT: u16 = 100;
const MAX_EPHEMERAL_ATTEMPTS: usize = 8;

pub fn is_port_available(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Allocates an available loopback TCP port starting at `preferred`, skipping `excluded`.
/// Matches Carton's `LoopbackPortAllocator` / `ApiPortPlanner`.
pub fn find_free_loopback_port(preferred: u16, excluded: &[u16]) -> u16 {
    let first = preferred.max(1);
    let last = first.saturating_add(MAX_SEQUENTIAL_PROBE_COUNT - 1);

    for candidate in first..=last {
        if excluded.contains(&candidate) {
            continue;
        }
        if is_port_available(candidate) {
            return candidate;
        }
    }

    for _ in 0..MAX_EPHEMERAL_ATTEMPTS {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", 0))
            && let Ok(addr) = listener.local_addr()
            && !excluded.contains(&addr.port())
        {
            return addr.port();
        }
    }

    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_next_port_when_preferred_bound_or_excluded() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let bound_port = listener.local_addr().unwrap().port();
        let next = find_free_loopback_port(bound_port, &[]);
        assert_ne!(next, bound_port);

        let skipped = find_free_loopback_port(49210, &[49210, 49211]);
        assert!(skipped != 49210 && skipped != 49211);
    }
}
