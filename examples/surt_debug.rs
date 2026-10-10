fn main() {
    let surt = webfold::warc::surt_for("https://www.example.com/foo/bar?q=1");
    println!("surt = {surt:?}");
    println!(
        "starts_with expected: {}",
        surt.starts_with("https://com,example,www.")
    );
}
