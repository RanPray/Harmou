//! machine FOLDER WIDTH HEIGHT: makes the machine for a start of HarmonyOS in FOLDER/root, for tests on a computer. Then it stays
//! and puts in what comes on the standard input, one a line: "tap X Y", "swipe X Y X Y", "key CODE".
use harmou::machine::{prepare, Finger, Machine};
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut input = prepare(a[1].as_ref(), &Machine { w: a[2].parse().unwrap(), h: a[3].parse().unwrap(), zone: "Etc/UTC" }).unwrap();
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
            _ => eprintln!("what is {l:?}?"),
        }
    }
}
