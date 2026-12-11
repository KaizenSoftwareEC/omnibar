use omnibar_core::{
    demo_snapshots, sort_snapshots, MemorySecretStore, ProviderId, ProviderSnapshot, SecretStore,
    SnapshotStatus,
};

#[test]
fn demo_snapshots_are_alphabetical_antigravity_claude_codex_kimi() {
    let snaps = demo_snapshots(1_700_000_000);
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
    let snaps = demo_snapshots(1_700_000_000);
    for snap in &snaps {
        for w in &snap.windows {
            let r = w.remaining_percent();
            assert!((0.0..=100.0).contains(&r), "remaining {r} out of range");
        }
    }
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
