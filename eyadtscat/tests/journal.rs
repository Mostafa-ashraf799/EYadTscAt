use eyadtscat::journal::Journal;
use eyadtscat::task::split_primes;
use std::io::Write;
use std::path::PathBuf;

fn file(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("eyad-journal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

#[test]
fn saved_results_come_back_and_a_torn_record_is_dropped() {
    let (path, tasks) = (file("torn"), split_primes(1000, 4));
    let (mut j, saved) = Journal::open(&path, &tasks, 2).unwrap();
    assert!(saved.is_empty());
    j.save(2, &7u64.to_le_bytes()).unwrap();
    drop(j);
    // Power cut in the middle of the next record.
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&[3, 0, 0, 0, 8, 0]).unwrap();
    let (mut j, saved) = Journal::open(&path, &tasks, 2).unwrap();
    assert_eq!(saved, vec![(2, 7u64.to_le_bytes().to_vec())]);
    j.save(3, &9u64.to_le_bytes()).unwrap();
    drop(j);
    assert_eq!(Journal::open(&path, &tasks, 2).unwrap().1.len(), 2);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn another_job_or_an_unrelated_file_is_left_alone() {
    let path = file("other");
    drop(Journal::open(&path, &split_primes(1000, 4), 2).unwrap());
    assert!(Journal::open(&path, &split_primes(2000, 4), 2).is_err());
    assert!(Journal::open(&path, &split_primes(1000, 4), 1).is_err());
    std::fs::write(&path, "my notes").unwrap();
    assert!(Journal::open(&path, &split_primes(1000, 4), 2).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "my notes");
    std::fs::remove_file(path).unwrap();
}
