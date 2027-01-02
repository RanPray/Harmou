//! machine FOLDER WIDTH HEIGHT: makes the machine for a start of HarmonyOS in FOLDER/root, for tests on a computer. Then it stays
//! and puts in what comes on the standard input, one a line: "tap X Y", "swipe X Y X Y", "key CODE", "battery PERCENT STATUS" (2 charges, 3 does not).
use harmou::locale::Locale;
use harmou::machine::{battery, prepare, Battery, Finger, Machine};
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut input = prepare(a[1].as_ref(), &Machine { w: a[2].parse().unwrap(), h: a[3].parse().unwrap(), zone: "Etc/UTC", language: Locale::Indonesian }).unwrap();
    let power = |level, status| battery(&std::path::Path::new(&a[1]).join("root"), &Battery { level, status, plugged: if status == 2 { 2 } else { 0 }, temperature: 300, millivolts: 4000 }).unwrap();
    power(80, 3);
    println!("ready");
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    for l in std::io::stdin().lines().map_while(Result::ok) {
        let w: Vec<&str> = l.split(' ').collect();
        let n: Vec<i32> = w[1..].iter().filter_map(|n| n.parse().ok()).collect();
        match (w[0], &n[..]) {
            ("tap", [x, y]) => { input.touch(0, Finger::Down, *x, *y, 1); wait(60); input.touch(0, Finger::Up, *x, *y, 0); }
            ("swipe", [x, y, to_x, to_y]) => {
                input.touch(0, Finger::Down, *x, *y, 1);
                for i in 1..=20 { wait(12); input.touch(0, Finger::Move, x + (to_x - x) * i / 20, y + (to_y - y) * i / 20, 1); }
                input.touch(0, Finger::Up, *to_x, *to_y, 0);
            }
            ("key", [c]) => { input.key(*c as u16, true); wait(80); input.key(*c as u16, false); }
            ("battery", [level, status]) => power(*level, *status),
            _ => eprintln!("what is {l:?}?"),
        }
    }
}
