use std::io::{self, BufRead, Write};

fn read_line(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

/// `[y/N]` prompt. Anything but y/yes is a no.
pub fn yes_no(prompt: &str) -> bool {
    read_line(&format!("{prompt} [y/N] ")).is_ok_and(|a| matches!(a.to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// The user must type `word` exactly.
pub fn typed(prompt: &str, word: &str) -> bool {
    read_line(&format!("{prompt} Type \"{word}\" to confirm: ")).is_ok_and(|a| a == word)
}
