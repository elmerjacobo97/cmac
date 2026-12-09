use std::fmt;

/// Size in bytes. Displayed in base 1000 (same as Finder on macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Size(pub u64);

impl Size {
    pub fn bytes(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
        if self.0 < 1000 {
            return write!(f, "{} B", self.0);
        }
        let mut value = self.0 as f64;
        let mut unit = 0;
        while value >= 1000.0 && unit < UNITS.len() - 1 {
            value /= 1000.0;
            unit += 1;
        }
        write!(f, "{value:.1} {}", UNITS[unit])
    }
}

impl std::str::FromStr for Size {
    type Err = String;

    /// Parses `500`, `500KB`, `1.5GB` (base 1000, case-insensitive).
    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim().to_ascii_lowercase();
        let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
        let (num, unit) = s.split_at(split);
        let value: f64 = num.parse().map_err(|_| format!("invalid size: {s:?}"))?;
        let mult: f64 = match unit.trim() {
            "" | "b" => 1.0,
            "k" | "kb" => 1e3,
            "m" | "mb" => 1e6,
            "g" | "gb" => 1e9,
            "t" | "tb" => 1e12,
            other => return Err(format!("unknown size unit: {other:?}")),
        };
        Ok(Size((value * mult) as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::Size;

    #[test]
    fn parses_sizes() {
        assert_eq!("500".parse(), Ok(Size(500)));
        assert_eq!("1.5GB".parse(), Ok(Size(1_500_000_000)));
        assert_eq!(" 20 mb ".parse(), Ok(Size(20_000_000)));
        assert!("abc".parse::<Size>().is_err());
        assert!("5 parsecs".parse::<Size>().is_err());
    }


    #[test]
    fn formats_in_base_1000() {
        assert_eq!(Size(0).to_string(), "0 B");
        assert_eq!(Size(999).to_string(), "999 B");
        assert_eq!(Size(1_000).to_string(), "1.0 KB");
        assert_eq!(Size(1_500_000).to_string(), "1.5 MB");
        assert_eq!(Size(2_000_000_000_000).to_string(), "2.0 TB");
    }
}
