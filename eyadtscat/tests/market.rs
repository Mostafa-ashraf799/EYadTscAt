use eyadtscat::market::*;
use eyadtscat::task::Task;

const JOB: [Task; 2] = [Task::Primes { from: 0, to: 100_000 }, Task::Primes { from: 100_000, to: 200_000 }];

fn offer(price: Milli, kinds: u8) -> Option<Offer> {
    Some(Offer { kinds, threads: 4, cpu_percent: 50, price })
}

#[test]
fn offers_round_trip_and_bad_ones_are_refused() {
    let o = offer(250, PRIMES | AI).unwrap();
    assert_eq!(Offer::decode(&o.encode()), Some(o));
    assert_eq!(Offer::decode(&o.encode()[1..]), None);
    assert_eq!(Offer::decode(&Offer { price: MAX_PRICE + 1, ..o }.encode()), None);
    assert_eq!(Task::decode(ASK_OFFER), None);
}

#[test]
fn amounts_are_exact() {
    assert_eq!(parse_ter("12"), Some(12_000));
    assert_eq!(parse_ter("0.5"), Some(500));
    assert_eq!(parse_ter("1.007"), Some(1_007));
    for bad in ["", ".5", "1.0001", "-1", "1,5", "+2", "99999999999999999999"] {
        assert_eq!(parse_ter(bad), None, "{bad}");
    }
    assert_eq!(show(1_007), "1.007");
}

#[test]
fn chooses_cheap_devices_that_fit_the_job_and_budget() {
    // 20 units in all; two replicas.
    let offers = [offer(30, PRIMES), offer(10, PRIMES), None, offer(1, RENDER), offer(20, PRIMES)];
    assert_eq!(choose(&JOB, &offers, 2, 100, 10_000), Ok(vec![1, 4, 0]));
    // Worst case with all three is 20 * (30 + 20); the dearest is dropped.
    assert_eq!(choose(&JOB, &offers, 2, 100, 600), Ok(vec![1, 4]));
    assert!(choose(&JOB, &offers, 2, 100, 599).is_err());
    assert!(choose(&JOB, &offers, 2, 15, 10_000).is_err());
}

#[test]
fn wallet_adds_up_and_refuses_damage() {
    let path = std::env::temp_dir().join(format!("eyad-wallet-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    Wallet::add(&path, 5_000).unwrap();
    Wallet::pay(&path, "aa", 10, 30).unwrap();
    Wallet::pay(&path, "aa", 10, 30).unwrap();
    let w = Wallet::read(&path).unwrap();
    assert_eq!((w.balance(), w.owed["aa"]), (4_400, (2, 600)));
    std::fs::write(&path, "add,5000\npay,aa,1").unwrap();
    assert!(Wallet::read(&path).is_err());
    std::fs::remove_file(&path).unwrap();
}
