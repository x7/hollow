use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hollow_core::Network;
use hollow_core::sync::{Shared, Syncer};
use hollow_core::wallet::{Restore, Wallet};

fn fresh(name: &str) -> (PathBuf, Shared) {
    let dir = std::env::temp_dir().join(format!("hollow-{name}-{}", std::process::id()));
    let (wallet, _) = Wallet::create(&dir, "Busy", "first password", Network::Mainnet, Restore::Fresh, Some(1)).unwrap();

    (dir, Arc::new(Mutex::new(wallet)))
}

fn grow(wallet: &Shared, round: usize) {
    let label = "x".repeat(round * 7919 % 200_000);
    wallet.lock().unwrap().state.accounts[0].labels = vec![String::new(), label];
}

#[test]
fn saves_never_mix() {
    let (dir, wallet) = fresh("mix");
    let path = wallet.lock().unwrap().path().to_path_buf();
    let stop = AtomicBool::new(false);
    let mut failed = 0;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut syncer = Syncer::new();
            while !stop.load(Ordering::Relaxed) {
                let _ = syncer.save(&wallet);
            }
        });

        let until = Instant::now() + Duration::from_secs(6);
        let mut round = 0;
        while Instant::now() < until {
            round += 1;
            grow(&wallet, round);
            let saved = wallet.lock().unwrap().save();
            failed += saved.is_err() as u32;
            if round.is_multiple_of(5) {
                failed += Wallet::open(&path, "first password").is_err() as u32;
            }
        }

        stop.store(true, Ordering::Relaxed);
    });
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(failed, 0, "saves failed or left an unreadable file");
}

#[test]
fn old_password_never_comes_back() {
    let (dir, wallet) = fresh("password");
    let path = wallet.lock().unwrap().path().to_path_buf();
    let stop = AtomicBool::new(false);
    let mut stale = 0;
    grow(&wallet, 25);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut syncer = Syncer::new();
            while !stop.load(Ordering::Relaxed) {
                let _ = syncer.save(&wallet);
                std::thread::sleep(Duration::from_millis(1));
            }
        });

        let mut old = "first password".to_string();
        for round in 0..12 {
            let new = format!("password number {round}");
            let _ = wallet.lock().unwrap().change_password(&old, &new);
            for _ in 0..2 {
                stale += Wallet::open(&path, &new).is_err() as u32;
            }

            old = new;
        }

        stop.store(true, Ordering::Relaxed);
    });
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(stale, 0, "the file was readable with the old password only, or damaged");
}
