use eyadtscat::hub::{Accounts, Message, SavedJob, MAX_REQUEST};
use eyadtscat::market::{Offer, PRIMES};
use eyadtscat::task::Task;

#[test]
fn messages_round_trip_and_junk_is_refused() {
    let tasks = vec![Task::Primes { from: 0, to: 10 }, Task::Generate { prompt: "hi".into(), max_tokens: 4 }];
    for m in [
        Message::Announce(Offer { kinds: PRIMES, threads: 2, cpu_percent: 50, price: 3 }),
        Message::Submit { replicas: 2, max_price: 10, budget: 500, tasks: tasks.clone() },
        Message::Status,
        Message::Fetch(7),
        Message::Balance,
    ] {
        let bytes = m.encode();
        assert_eq!(Message::decode(&bytes), Some(m));
        assert_eq!(Message::decode(&bytes[..bytes.len() - 1]), None);
    }
    for bad in [
        Message::Submit { replicas: 0, max_price: 1, budget: 1, tasks: tasks.clone() },
        Message::Submit { replicas: 9, max_price: 1, budget: 1, tasks },
        Message::Submit { replicas: 2, max_price: 1, budget: 1, tasks: vec![] },
    ] {
        assert_eq!(Message::decode(&bad.encode()), None);
    }
    assert_eq!(Message::decode(&vec![3; MAX_REQUEST + 1]), None);
}

#[test]
fn accounts_add_up_and_refuse_damage() {
    let path = std::env::temp_dir().join(format!("eyad-accounts-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let (renter, device) = ("a".repeat(64), "b".repeat(64));
    assert_eq!(Accounts::read(&path).unwrap().balance(&renter), 0);
    Accounts::credit(&path, &renter, 1_000).unwrap();
    Accounts::approve(&path, &device).unwrap();
    Accounts::pay(&path, &renter, &device, 10, 30).unwrap();
    let a = Accounts::read(&path).unwrap();
    assert_eq!((a.balance(&renter), a.owed[&device], a.approved.contains(&device)), (700, (1, 300), true));
    // A line cut off by a crash must not be read as a smaller amount.
    std::fs::write(&path, format!("credit,{renter},10")).unwrap();
    assert!(Accounts::read(&path).is_err());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_saved_job_reads_back_and_a_cut_one_is_refused() {
    let job = SavedJob { spent: 9, devices: vec![("c".repeat(64), 3)], request: vec![] };
    let bytes = job.encode();
    assert_eq!(SavedJob::decode(&bytes), Some(job));
    assert_eq!(SavedJob::decode(&bytes[..bytes.len() - 1]), None);
}
