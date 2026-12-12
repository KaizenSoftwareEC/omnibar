use omnibar_core::{
    sort_snapshots, MemorySecretStore, ProviderId, ProviderSnapshot, QuotaWindow, SecretStore,
    SnapshotStatus,
};

#[test]
fn all_ordered_is_alphabetical_antigravity_claude_codex_kimi() {
    assert_eq!(
        ProviderId::all_ordered(),
        [
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi
        ]
    );
}

#[test]
fn sort_snapshots_orders_by_display_name() {
    let mk = |p: ProviderId| ProviderSnapshot {
        provider: p,
        plan: None,
        windows: vec![],
        balances: vec![],
        status: SnapshotStatus::Ok,
        fetched_at_unix: 0,
        stale: false,
        detail: None,
        detail_value: None,
    };
    let mut snaps = vec![
        mk(ProviderId::Kimi),
        mk(ProviderId::Claude),
        mk(ProviderId::Antigravity),
        mk(ProviderId::Codex),
    ];
    sort_snapshots(&mut snaps);
    let ids: Vec<ProviderId> = snaps.iter().map(|s| s.provider).collect();
    assert_eq!(
        ids,
        vec![
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi
        ]
    );
}

#[test]
fn remaining_percent_clamps_used_percent() {
    let mk = |used: f64| QuotaWindow {
        id: "w".into(),
        label: "w".into(),
        used_percent: used,
        resets_at_unix: None,
        window_seconds: None,
    };
    assert_eq!(mk(30.0).remaining_percent(), 70.0);
    assert_eq!(mk(120.0).remaining_percent(), 0.0);
    assert_eq!(mk(0.0).remaining_percent(), 100.0);
}

#[test]
fn memory_secret_store_round_trips_and_deletes() {
    let store = MemorySecretStore::default();
    assert!(store.get(ProviderId::Claude, "default").unwrap().is_none());
    store.set(ProviderId::Claude, "default", "sk-test").unwrap();
    assert_eq!(
        store.get(ProviderId::Claude, "default").unwrap().as_deref(),
        Some("sk-test")
    );
    store.delete(ProviderId::Claude, "default").unwrap();
    assert!(store.get(ProviderId::Claude, "default").unwrap().is_none());
}
