use super::*;

const T0: u64 = 1_800_000_000 - 1_800_000_000 % BUCKET_SECS;

fn sample(at: u64, app: u64) -> Sample {
    Sample {
        at,
        app,
        interface: app * 2,
        tabs: app / 2,
        handles: 100,
        threads: 20,
        fresh: false,
    }
}

fn folder() -> PathBuf {
    let root = std::env::temp_dir().join(format!("oluza-health-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn five_samples_make_one_point_with_their_average_and_peak() {
    let mut history = History::default();
    for (i, app) in [10, 20, 30, 40, 50].into_iter().enumerate() {
        assert!(!history.push(sample(T0 + i as u64 * 60, app)));
    }
    let open = history.points();
    assert_eq!(open.len(), 1, "the five minutes being filled are shown");
    assert!(
        history.push(sample(T0 + BUCKET_SECS, 70)),
        "a new five minutes closes the last"
    );
    let points = history.points();
    assert_eq!(points.len(), 2);
    let first = points[0];
    assert_eq!(first.at, T0);
    assert_eq!((first.app, first.app_peak), (30, 50));
    assert_eq!((first.interface, first.interface_peak), (60, 100));
    assert_eq!((first.tabs, first.tabs_peak), (15, 25));
    assert_eq!(points[1].app, 70);
}

#[test]
fn the_ring_keeps_seven_days_and_drops_older_points() {
    let mut history = History::default();
    let total = MAX_POINTS as u64 + 50;
    for i in 0..total {
        history.push(sample(T0 + i * BUCKET_SECS, i));
    }
    let points = history.points();
    // The closed points fill seven days; the open one sits on top.
    assert!(points.len() <= MAX_POINTS + 1);
    let newest = points.last().unwrap().at;
    assert!(points.iter().all(|p| p.at >= newest - KEEP_SECS));
    assert!(points.windows(2).all(|w| w[0].at < w[1].at));
    assert_eq!(points.last().unwrap().app, total - 1);
}

#[test]
fn a_clock_that_goes_back_keeps_the_history_in_order() {
    let mut history = History::default();
    for i in 0..10 {
        history.push(sample(T0 + i * BUCKET_SECS, 1));
    }
    history.push(sample(T0 + 3 * BUCKET_SECS, 2));
    let points = history.points();
    assert!(points.windows(2).all(|w| w[0].at < w[1].at));
    assert_eq!(points.last().unwrap().at, T0 + 3 * BUCKET_SECS);
}

#[test]
fn the_file_round_trips_and_a_damaged_one_is_replaced() {
    let root = folder();
    let path = root.join("health").join("history.bin");
    let mut history = History::default();
    for i in 0..20 {
        let mut s = sample(T0 + i * BUCKET_SECS, 1_000 + i);
        s.fresh = i < 3;
        history.push(s);
    }
    history.save(&path).unwrap();
    let loaded = History::load(&path);
    let closed = &history.points()[..19];
    assert_eq!(loaded.points(), closed);
    assert!(loaded.points()[0].fresh && !loaded.points()[5].fresh);

    // Every kind of damage gives an empty history, never a panic.
    let good = fs::read(&path).unwrap();
    let mut flipped = good.clone();
    flipped[HEADER_BYTES + 9] ^= 0xff;
    let mut versioned = good.clone();
    versioned[4] = 9;
    for bad in [
        flipped,
        versioned,
        good[..good.len() - 3].to_vec(),
        b"not a history".to_vec(),
        vec![0; MAX_FILE_BYTES + 1],
        Vec::new(),
    ] {
        fs::write(&path, &bad).unwrap();
        assert!(History::load(&path).points().is_empty());
    }

    // The next save replaces the damaged file.
    let mut fresh = History::load(&path);
    fresh.push(sample(T0, 5));
    fresh.push(sample(T0 + BUCKET_SECS, 6));
    fresh.save(&path).unwrap();
    assert_eq!(History::load(&path).points().len(), 1);
    assert!(History::load(&root.join("missing.bin")).points().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_full_file_stays_under_its_cap() {
    let mut history = History::default();
    for i in 0..(MAX_POINTS as u64 * 2) {
        history.push(sample(T0 + i * BUCKET_SECS, i));
    }
    let bytes = history.encode();
    assert!(bytes.len() <= MAX_FILE_BYTES);
    assert_eq!(History::decode(&bytes).unwrap().points().len(), MAX_POINTS);
}

/// 24 hours of five-minute points whose app memory follows `app(hour, i)`.
fn day(app: impl Fn(f64, u64) -> f64) -> Vec<Point> {
    (0..288u64)
        .map(|i| {
            let value = app(i as f64 / 12.0, i).max(0.0) as u64;
            Point {
                at: T0 + i * BUCKET_SECS,
                app: value,
                app_peak: value,
                interface: 300 * MB as u64,
                interface_peak: 300 * MB as u64,
                ..Point::default()
            }
        })
        .collect()
}

/// Deterministic noise in [-1, 1].
fn noise(i: u64) -> f64 {
    let x = i
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((x >> 33) as f64 / (1u64 << 31) as f64) - 1.0
}

fn end_of(points: &[Point]) -> u64 {
    points.last().unwrap().at + BUCKET_SECS
}

#[test]
fn flat_memory_is_not_a_leak() {
    let points = day(|_, i| 200.0 * MB + noise(i) * 2.0 * MB);
    let leak = leak_watch(&points, end_of(&points));
    assert!(!leak.growing);
    assert!(leak.app_per_hour.unwrap().abs() < MB);
    assert_eq!(leak.interface_per_hour, Some(0.0));
}

#[test]
fn slow_steady_growth_is_a_leak() {
    let points = day(|hour, i| 200.0 * MB + hour * 30.0 * MB + noise(i) * 5.0 * MB);
    let leak = leak_watch(&points, end_of(&points));
    assert!(leak.growing);
    let rate = leak.app_per_hour.unwrap() / MB;
    assert!((29.0..31.0).contains(&rate), "{rate}");
}

#[test]
fn growth_under_twenty_mb_an_hour_is_not_a_leak() {
    let points = day(|hour, _| 200.0 * MB + hour * 10.0 * MB);
    assert!(!leak_watch(&points, end_of(&points)).growing);
}

#[test]
fn noise_without_a_clear_line_is_not_a_leak() {
    let points = day(|hour, i| 400.0 * MB + hour * 25.0 * MB + noise(i) * 600.0 * MB);
    let leak = leak_watch(&points, end_of(&points));
    assert!(!leak.growing, "{leak:?}");
}

#[test]
fn the_first_half_hour_and_short_histories_are_ignored() {
    // A start-up climb then a flat line: fresh points are left out.
    let mut points = day(|hour, _| {
        if hour < 0.5 {
            hour * 800.0 * MB
        } else {
            400.0 * MB
        }
    });
    for p in points.iter_mut().take(6) {
        p.fresh = true;
    }
    assert!(!leak_watch(&points, end_of(&points)).growing);
    let short = &day(|hour, _| hour * 100.0 * MB)[..LEAK_MIN_POINTS - 1];
    assert_eq!(leak_watch(short, end_of(short)), Leak::default());
}

#[test]
fn fit_line_reports_the_slope_and_how_well_it_fits() {
    let fit = fit_line(&[(0.0, 1.0), (1.0, 3.0), (2.0, 5.0)]).unwrap();
    assert!((fit.per_hour - 2.0).abs() < 1e-9 && (fit.r2 - 1.0).abs() < 1e-9);
    assert_eq!(fit_line(&[(1.0, 1.0)]), None);
    assert_eq!(fit_line(&[(1.0, 1.0), (1.0, 2.0)]), None);
}

fn entry(pid: u32, parent: u32, name: &str) -> ProcessEntry {
    ProcessEntry {
        pid,
        parent,
        threads: 1,
        name: name.into(),
    }
}

#[test]
fn per_tab_sums_cover_the_job_tree_and_name_the_largest() {
    let table = [
        entry(10, 1, "pwsh.exe"),
        entry(11, 10, "node.exe"),
        entry(12, 11, "conhost.exe"),
    ];
    let names: HashMap<u32, &str> = table.iter().map(|e| (e.pid, e.name.as_str())).collect();
    let memory = HashMap::from([
        (10, 40 * MB as u64),
        (11, 300 * MB as u64),
        (12, 5 * MB as u64),
    ]);
    // 13 ended after the job listed it.
    let tab = tab_memory(
        "s1",
        "api",
        &[10, 11, 12, 13],
        |pid| memory.get(&pid).copied(),
        &names,
    );
    assert_eq!(tab.private_bytes, 345 * MB as u64);
    assert_eq!(tab.processes, 3);
    assert_eq!(tab.top_process.as_deref(), Some("node.exe"));
    assert_eq!((tab.id.as_str(), tab.name.as_str()), ("s1", "api"));
    let empty = tab_memory("s2", "gone", &[], |_| None, &names);
    assert_eq!(
        (empty.private_bytes, empty.processes, empty.top_process),
        (0, 0, None)
    );
}

#[test]
fn the_webview_tree_is_the_apps_browser_and_everything_below_it() {
    let own = 100;
    let table = [
        entry(own, 1, "oluza-shell.exe"),
        entry(200, own, "msedgewebview2.exe"),
        entry(201, 200, "msedgewebview2.exe"),
        entry(202, 201, "msedgewebview2.exe"),
        entry(300, 7, "msedgewebview2.exe"), // another app's
        entry(400, own, "pwsh.exe"),
    ];
    let mut tree = webview_tree(&table, own);
    tree.sort_unstable();
    assert_eq!(tree, [200, 201, 202]);
}

#[test]
fn roles_come_from_the_type_switch() {
    let exe = r#""C:\WebView2\msedgewebview2.exe""#;
    assert_eq!(
        role_of(Some(&format!("{exe} --embedded-browser-webview=1"))),
        Role::Browser
    );
    assert_eq!(
        role_of(Some(&format!("{exe} --type=renderer --x"))),
        Role::Renderer
    );
    assert_eq!(
        role_of(Some(&format!("{exe} --type=gpu-process"))),
        Role::Gpu
    );
    assert_eq!(
        role_of(Some(&format!("{exe} --type=utility --utility-sub-type=x"))),
        Role::Utility
    );
    assert_eq!(
        role_of(Some(&format!("{exe} --type=crashpad-handler"))),
        Role::Other
    );
    assert_eq!(role_of(None), Role::Other);
}

/// Sampling cost: CPU per sample over the one-minute interval. Run with
/// `cargo test --release health::tests::bench_sample -- --ignored --nocapture`.
#[test]
#[ignore]
fn bench_sample() {
    let engine = Engine::new(Arc::new(|_| {}));
    let mut sampler = Sampler::default();
    sampler.sample(&engine, platform::memory());
    let runs = 20u32;
    let before = platform::current_thread_cpu();
    for _ in 0..runs {
        sampler.sample(&engine, platform::memory());
    }
    let per_sample = (platform::current_thread_cpu() - before) / runs;
    let share = per_sample.as_secs_f64() / SAMPLE_INTERVAL.as_secs_f64() * 100.0;
    println!("health sample: {per_sample:?} CPU each, {share:.4}% of one core");
    assert!(share < 0.5);
}

#[test]
fn csv_has_one_row_per_point_with_utc_times() {
    let points = [Point {
        at: 1_762_819_500,
        app: 1,
        interface: 2,
        tabs: 3,
        handles: 4,
        threads: 5,
        ..Point::default()
    }];
    assert_eq!(
        csv(&points),
        "time,app,interface,tabs,handles,threads
2025-11-11T00:05:00Z,1,2,3,4,5
"
    );
    assert_eq!(utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
}
