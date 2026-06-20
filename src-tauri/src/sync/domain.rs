#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resolution {
    NoChange,
    UseHost,
    UseClient,
    Conflict,
}

pub(crate) fn resolve(
    host_dirty: bool,
    client_dirty: bool,
    host_revision: i64,
    client_base: i64,
) -> Resolution {
    match (host_dirty, client_dirty, host_revision == client_base) {
        (false, false, true) => Resolution::NoChange,
        (false, false, false) => Resolution::UseHost,
        (false, true, true) => Resolution::UseClient,
        (true, false, _) => Resolution::UseHost,
        (true, true, _) | (false, true, false) => Resolution::Conflict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_dirty_side_wins_without_conflict() {
        assert!(matches!(resolve(false, true, 4, 4), Resolution::UseClient));
        assert!(matches!(resolve(true, false, 4, 4), Resolution::UseHost));
    }

    #[test]
    fn two_dirty_sides_create_conflict() {
        assert!(matches!(resolve(true, true, 4, 4), Resolution::Conflict));
    }

    #[test]
    fn stale_clean_client_receives_host() {
        assert!(matches!(resolve(false, false, 5, 4), Resolution::UseHost));
    }
}
