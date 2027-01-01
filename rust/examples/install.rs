//! Makes HarmonyOS' files out of an update package on a computer, as the app does on a phone: `install PACKAGE.zip FOLDER`
fn main() -> std::io::Result<()> {
    let a: Vec<_> = std::env::args().collect();
    let f = std::fs::File::open(&a[1])?;
    let p = harmou::firmware::look(&f)?;
    println!("{p:?}\nfor Harmou: {}", p.fits());
    let (t, mut last) = (std::time::Instant::now(), 0);
    harmou::firmware::install(&f, &p, a[2].as_ref(), &mut |p| { let n = (p * 20.0) as u32; if n != last { last = n; println!("{}% after {:?}", n * 5, t.elapsed()); } true })?;
    println!("done after {:?}", t.elapsed());
    Ok(())
}
