//! What a text becomes: `cargo run -p applause-speech --example say -- "Hello."`
fn main() {
    for text in std::env::args().skip(1) {
        let line = applause_speech::say(&text);
        println!("{}\n  {:.2} s", line.spelled(), line.seconds());
        println!("  sung: {}", applause_speech::spread(&text).join(" "));
    }
}
