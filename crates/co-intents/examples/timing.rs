//! Times loading, building and each check apart: `timing <facts> <checks> [steps] [seconds] [answers]`.
use co_intents::{
    Bound,
    Check,
    CrateFacts,
    Program,
};
use std::{
    env,
    fs,
    path::Path,
    time::{
        Duration,
        Instant,
    },
};

fn main() {
    let words: Vec<String> = env::args().collect();
    let steps = words.get(3).and_then(|n| n.parse().ok()).unwrap_or(400_000);
    let secs = words.get(4).and_then(|n| n.parse().ok()).unwrap_or(20);
    let from = Instant::now();
    let facts = CrateFacts::read(Path::new(&words[1])).unwrap();
    let read = from.elapsed();
    let from = Instant::now();
    let program = Program::new(&facts);
    let built = from.elapsed();
    println!("read {read:.3?} build {built:.3?}");
    let checks = Check::read(&fs::read_to_string(&words[2]).unwrap()).unwrap();
    let mut out = String::new();
    for check in &checks {
        let from = Instant::now();
        match check.run_within(
            &program,
            Bound {
                steps,
                time: Duration::from_secs(secs),
            },
        ) {
            Ok(answer) => {
                let (yes, no, open) = answer.counted();
                let text = answer.to_string();
                let cut = text.matches("at its bound").count()
                    + text.matches("too many steps").count();
                println!(
                    "{:<40} {:>8.3?} places {:>6} yes {yes} no {no} open {open} cut {cut} finished {}",
                    text.lines().next().unwrap_or(""),
                    from.elapsed(),
                    answer.places.len(),
                    answer.finished
                );
                out.push_str(&text);
            }
            Err(why) => println!("refused {why}"),
        }
    }
    if let Some(file) = words.get(5) {
        fs::write(file, out).unwrap();
    }
}
