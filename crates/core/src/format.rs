use crate::model::Language;

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// A size split so the UI can style the unit apart: `("12.4", "GB")`,
/// `("12,4", "GB")` in Portuguese. Three significant digits at most, 1024-based.
pub fn size_parts(bytes: u64, language: Language) -> (String, &'static str) {
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = match value {
        _ if unit == 0 => 0,
        value if value < 9.995 => 2,
        value if value < 99.95 => 1,
        _ => 0,
    };
    let number = format!("{value:.decimals$}");
    let number = match language {
        Language::English => number,
        Language::Portuguese => number.replace('.', ","),
    };
    (number, UNITS[unit])
}

pub fn size(bytes: u64, language: Language) -> String {
    let (value, unit) = size_parts(bytes, language);
    format!("{value} {unit}")
}

/// `12,480` or `12.480`.
pub fn count(value: u64, language: Language) -> String {
    let separator = match language {
        Language::English => ',',
        Language::Portuguese => '.',
    };
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    grouped
}
