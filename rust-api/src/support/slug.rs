//! URL slugs: ASCII lower-case words joined by dashes ("Smart Watch 2" -> "smart-watch-2")

pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(80);
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "item".to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::slugify;

    #[test]
    fn slugs() {
        assert_eq!(slugify("  Home & Kitchen!! "), "home-kitchen");
        assert_eq!(slugify("Ünïcode"), "n-code");
        assert_eq!(slugify("***"), "item");
    }
}
