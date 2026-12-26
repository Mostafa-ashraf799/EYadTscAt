use eyadtscat::sched::Sched;
use eyadtscat::task::split_primes;
use eyadtscat::ledger;

#[test]
fn the_liar_is_marked_and_honest_workers_are_counted() {
    let mut s = Sched::new(split_primes(1000, 1), 2);
    let (a, b) = (s.assign(0).unwrap(), s.assign(1).unwrap());
    assert!(s.submit(a, 0, vec![1; 8]).is_empty());
    assert!(s.submit(b, 1, vec![2; 8]).is_empty());
    let c = s.assign(2).unwrap();
    assert_eq!(s.submit(c, 2, vec![2; 8]), vec![(0, false), (1, true), (2, true)]);
}

#[test]
fn totals_add_up_and_skip_junk() {
    let p = std::env::temp_dir().join(format!("eyad-ledger-{}", std::process::id()));
    std::fs::write(&p, "junk\n").unwrap();
    for (id, ok) in [("aa", true), ("aa", true), ("bb", false)] {
        ledger::record(&p, id, 0, ok).unwrap();
    }
    let t = ledger::totals(&p).unwrap();
    assert_eq!((t["aa"].matched, t["bb"].mismatched, t.len()), (2, 1, 2));
    std::fs::remove_file(p).unwrap();
}

/// Workers 0 and 2 are honest, worker 1 lies. Returns the scheduler afterwards.
fn with_a_liar(tasks: Vec<eyadtscat::task::Task>) -> Sched {
    let mut s = Sched::new(tasks, 2);
    for _ in 0..100 {
        for w in [0, 1, 2] {
            if let Some(i) = s.assign(w) {
                s.submit(i, w, vec![if w == 1 { 9 } else { 1 }; 8]);
            }
        }
    }
    s
}

#[test]
fn a_repeat_liar_gets_no_more_work_and_the_job_still_finishes() {
    let s = with_a_liar(split_primes(1000, 20));
    assert!(s.banned(1) && !s.banned(0) && !s.banned(2));
    assert_eq!(s.progress(), (20, 20));
}

#[test]
fn differing_ai_text_is_not_punished() {
    let tasks = (0..20).map(|n| eyadtscat::task::Task::Generate { prompt: n.to_string(), max_tokens: 8 }).collect();
    let s = with_a_liar(tasks);
    assert!(!s.banned(1));
}
