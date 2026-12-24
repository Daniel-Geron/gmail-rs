//! Finds one-time codes ("G-482910 is your Google verification code", "קוד האימות שלך: 5521",
//! "Steam Guard code: F7G2K") so a notification or the open mail can offer "Copy code".

/// Words that say a number nearby is a code.
fn keyword_at(low: &[char], i: usize) -> Option<usize> {
    const WORDS: &[&str] = &["verification", "passcode", "one-time", "one time", "security code", "login code", "sign-in code", "otp", "2fa", "code", "pin", "verify", "קוד", "אימות", "סיסמה חד", "סיסמא חד", "חד פעמי", "חד-פעמי", "コード", "確認"];
    for w in WORDS {
        let wc: Vec<char> = w.chars().collect();
        if low.len() >= i + wc.len() && low[i..i + wc.len()] == wc[..] {
            let ascii = wc.iter().all(|c| c.is_ascii());
            // English words stand alone ("pin", not "shipping"; "code", not "barcode" is fine either way)
            let before_ok = !ascii || i == 0 || !low[i - 1].is_alphanumeric();
            let end = i + wc.len();
            let after_ok = !ascii || end >= low.len() || !low[end].is_alphanumeric() || matches!(low[end], 's');
            if before_ok && after_ok {
                return Some(end);
            }
        }
    }
    None
}

/// A code in a subject and text, if they read like a sign-in or verification mail.
pub fn find(subject: &str, text: &str) -> Option<String> {
    let all = format!("{subject}\n{text}");
    let c: Vec<char> = all.chars().collect();
    let low: Vec<char> = all.to_lowercase().chars().collect();
    if low.len() != c.len() {
        return None; // odd lowercase forms (İ): positions wouldn't line up
    }
    let keys: Vec<(usize, usize)> = (0..low.len()).filter_map(|i| keyword_at(&low, i).map(|e| (i, e))).collect();
    if keys.is_empty() {
        return None;
    }
    let lows: String = low.iter().collect();
    let sales = ["% off", "discount", "coupon", "promo", "sale", "הנחה", "קופון"].iter().any(|w| lows.contains(w));
    // candidates: (start, end, code)
    let mut cands: Vec<(usize, usize, String)> = vec![];
    let mut i = 0;
    while i < c.len() {
        let boundary = |k: usize| k == 0 || !c[k - 1].is_alphanumeric() && !matches!(c[k - 1], '$' | '€' | '£' | '₪' | '#' | '.' | ',' | ':' | '/' | '+' | '-');
        let end_ok = |j: usize| j >= c.len() || !c[j].is_alphanumeric() && !matches!(c[j], '%' | '$' | '₪' | '/') && !(matches!(c[j], '.' | ',' | ':' | '-') && c.get(j + 1).is_some_and(|n| n.is_ascii_digit()));
        if !boundary(i) {
            i += 1;
            continue;
        }
        // F7G2K (Steam Guard): capitals and digits, both, soon after a keyword
        if c[i].is_ascii_uppercase() || c[i].is_ascii_digit() {
            let mut j = i;
            while j < c.len() && (c[j].is_ascii_uppercase() || c[j].is_ascii_digit()) {
                j += 1;
            }
            let tok = &c[i..j];
            if tok.iter().any(|x| x.is_ascii_uppercase()) && tok.iter().any(|x| x.is_ascii_digit()) {
                let near = keys.iter().any(|&(_, e)| e <= i && i - e <= 60);
                if (5..=8).contains(&tok.len()) && end_ok(j) && near && !sales {
                    cands.push((i, j, tok.iter().collect()));
                }
                i = j;
                continue;
            }
        }
        // G-482910 (Google)
        if c[i] == 'G' && c.get(i + 1) == Some(&'-') {
            let mut j = i + 2;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            if (4..=8).contains(&(j - i - 2)) && end_ok(j) {
                cands.push((i, j, c[i + 2..j].iter().collect()));
            }
            i = j.max(i + 1);
            continue;
        }
        if c[i].is_ascii_digit() {
            // digits, maybe split once by a space or dash: 123 456, 123-456
            let mut j = i;
            let mut digits = String::new();
            let mut split = false;
            while j < c.len() {
                if c[j].is_ascii_digit() {
                    digits.push(c[j]);
                    j += 1;
                } else if !split && matches!(c[j], ' ' | '-') && digits.len() == 3 && c.get(j + 1).is_some_and(|d| d.is_ascii_digit()) {
                    split = true;
                    j += 1;
                } else {
                    break;
                }
            }
            let n = digits.len();
            let year = n == 4 && digits.parse::<u32>().is_ok_and(|y| (1900..=2100).contains(&y));
            let ok_len = if split { n == 6 } else { (4..=8).contains(&n) };
            if ok_len && end_ok(j) && !year {
                cands.push((i, j, digits));
            }
            i = j.max(i + 1);
            continue;
        }
        i += 1;
    }
    // the one closest to a keyword (within a sentence or two)
    cands
        .into_iter()
        .filter_map(|(s, e, code)| {
            let d = keys.iter().map(|&(ks, ke)| if ke <= s { s - ke } else if e <= ks { (ks - e) + 5 } else { 0 }).min()?;
            (d <= 80).then_some((d, code))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, code)| code)
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn codes() {
        assert_eq!(find("G-482910 is your Google verification code", "").as_deref(), Some("482910"));
        assert_eq!(find("Your sign-in code", "Your verification code is 123 456. It expires in 10 minutes.").as_deref(), Some("123456"));
        assert_eq!(find("קוד אימות", "קוד האימות שלך הוא 5521").as_deref(), Some("5521"));
        assert_eq!(find("Your Steam account: Access from new computer", "Here is the Steam Guard code you need to login to account x: F7G2K").as_deref(), Some("F7G2K"));
        assert_eq!(find("Microsoft account security code", "Please use the following security code for the Microsoft account: 7340215").as_deref(), Some("7340215"));
        assert_eq!(find("Discord", "Your one-time code: 88-12").as_deref(), None);
        assert_eq!(find("Login code", "Your code is 7G2KF.").as_deref(), Some("7G2KF"));
    }

    #[test]
    fn not_codes() {
        assert_eq!(find("Your order #123456 has shipped", "Track it at example.com"), None);
        assert_eq!(find("Receipt", "Total $1234.50, thanks"), None);
        assert_eq!(find("Shipping update", "Your package 5521 arrives at 10:30"), None);
        assert_eq!(find("Sale!", "Use code SAVE20 for 20% off"), None);
        assert_eq!(find("Verify your email", "Click the link to verify. © 2024 Example"), None);
        assert_eq!(find("Your code", "Call 052-1234567 for help"), None);
    }
}
