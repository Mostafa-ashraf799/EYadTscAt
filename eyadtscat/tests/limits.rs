use eyadtscat::limits::{temperature, Limits};
use eyadtscat::task::Task;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const JOB: Task = Task::Primes { from: 0, to: 3_000_000 };

fn timed(l: &Limits) -> (Vec<u8>, Duration) {
    let t = Instant::now();
    (JOB.run(None, l).unwrap(), t.elapsed())
}

#[test]
fn threads_and_cpu_limit_do_not_change_the_result() {
    let (full, fast) = timed(&Limits::default());
    let (many, _) = timed(&Limits { threads: 4, ..Limits::default() });
    let (slow, long) = timed(&Limits { cpu_percent: 25, ..Limits::default() });
    assert_eq!(full, many);
    assert_eq!(full, slow);
    assert!(long > fast * 2, "throttled {long:?} vs {fast:?}");
}

#[test]
fn pause_stops_work_until_resume() {
    let l = Arc::new(Limits::default());
    l.paused.store(true, Ordering::SeqCst);
    let other = l.clone();
    let job = std::thread::spawn(move || JOB.run(None, &other).unwrap());
    std::thread::sleep(Duration::from_millis(600));
    assert!(!job.is_finished());
    l.paused.store(false, Ordering::SeqCst);
    assert_eq!(job.join().unwrap().len(), 8);
}

#[test]
fn a_hot_device_waits_until_it_cools() {
    let dir = std::env::temp_dir().join(format!("eyad-thermal-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("zone0")).unwrap();
    let sensor = dir.join("zone0/temp");
    std::fs::write(&sensor, "90000\n").unwrap();
    assert_eq!(temperature(&dir), Some(90));
    let l = Limits { max_temp: Some(80), thermal_dir: dir.clone(), ..Limits::default() };
    let job = std::thread::spawn(move || Task::Primes { from: 0, to: 100 }.run(None, &l).unwrap());
    std::thread::sleep(Duration::from_millis(500));
    assert!(!job.is_finished());
    std::fs::write(&sensor, "60000\n").unwrap();
    assert_eq!(job.join().unwrap(), 25u64.to_le_bytes());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bad_limits_are_refused() {
    assert!(Limits { cpu_percent: 0, ..Limits::default() }.check().is_err());
    assert!(Limits { threads: 0, ..Limits::default() }.check().is_err());
    assert!(Limits { max_temp: Some(80), thermal_dir: "/nonexistent".into(), ..Limits::default() }.check().is_err());
}

#[test]
fn image_task_round_trips_and_is_bounded() {
    let task = |width, steps| Task::Image { prompt: "a fox".into(), width, height: 512, steps, seed: 7 };
    assert_eq!(Task::decode(&task(512, 8).encode()), Some(task(512, 8)));
    for bad in [task(128, 8), task(800, 8), task(500, 8), task(512, 1), task(512, 51)] {
        assert_eq!(Task::decode(&bad.encode()), None);
    }
    // A result must be a PNG of the size that was asked for.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&512u32.to_be_bytes());
    png.extend_from_slice(&512u32.to_be_bytes());
    assert!(task(512, 8).accepts(&png));
    assert!(!task(480, 8).accepts(&png));
    assert!(!task(512, 8).accepts(b"not a picture"));
}
