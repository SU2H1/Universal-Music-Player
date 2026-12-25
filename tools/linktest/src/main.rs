//! The PC's side: `linktest-pc [HOURS] [LOG FILE]`. It shows a code, waits for the phone's test for
//! HOURS (3 when left out), writes what it says into LOG FILE too, and then ends by itself. It
//! needs no installation or administrator rights and changes nothing on the PC.

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let hours = args.next().and_then(|h| h.parse().ok()).unwrap_or(3.0);
    let file = args.next().unwrap_or_else(|| "linktest-pc.log".into());
    let log = linktest::Log::new(true);
    let code = linktest::new_code();
    log.line(format!("CODE: {} {}", &code[..4], &code[4..]));
    let writer = log.clone();
    std::thread::spawn(move || loop {
        let _ = std::fs::write(&file, writer.text());
        std::thread::sleep(std::time::Duration::from_secs(1));
    });
    let result = tokio::runtime::Runtime::new()?.block_on(linktest::serve(&code, hours, log));
    std::thread::sleep(std::time::Duration::from_secs(2));
    result
}
