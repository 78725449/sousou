//! Action-owned input parsing/validation for wallet flows.

/// Parses a user-entered recharge amount into USDT cents.
/// Accepts `12.5`, `$12.5`, `20 USDT`, `20usdt`, and `1,000.5`.
pub fn parse_recharge_amount(raw: &str) -> Option<i64> {
    let token = raw.split_whitespace().next()?.trim();
    let cleaned = token
        .trim_start_matches('$')
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .replace(',', "");
    let amount: f64 = cleaned.parse().ok()?;
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    let cents = (amount * 100.0).round() as i64;
    (cents > 0).then_some(cents)
}

/// Infers the payout chain from a receiving address: TRON base58 (`T` + 33
/// chars), TON raw (`0:<64 hex>` / `-1:<64 hex>`) or TON user-friendly
/// 48-char base64url.
pub fn withdrawal_chain_for_address(addr: &str) -> Option<&'static str> {
    const B58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if addr.len() == 34 && addr.starts_with('T') && addr.chars().all(|c| B58.contains(c)) {
        return Some("TRC20");
    }
    if let Some(hex) = addr.strip_prefix("0:").or_else(|| addr.strip_prefix("-1:")) {
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some("TON");
        }
    }
    if addr.len() == 48
        && addr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '+' || c == '/')
    {
        return Some("TON");
    }
    None
}

/// Parses `金额 地址` (`$10 T...`) for the withdrawal action.
pub fn parse_withdraw_input(text: &str) -> Option<(i64, String)> {
    let mut parts = text.split_whitespace();
    let amount_str = parts.next()?;
    let address = parts.next()?.trim();
    if address.is_empty() {
        return None;
    }
    let cleaned = amount_str.trim_start_matches('$').replace(',', "");
    let amount: f64 = cleaned.parse().ok()?;
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    let cents = (amount * 100.0).round() as i64;
    (cents > 0).then(|| (cents, address.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recharge_amount_parser_matches_existing_forms() {
        assert_eq!(parse_recharge_amount("12.5"), Some(1250));
        assert_eq!(parse_recharge_amount("$20"), Some(2000));
        assert_eq!(parse_recharge_amount("20 USDT"), Some(2000));
        assert_eq!(parse_recharge_amount("20usdt"), Some(2000));
        assert_eq!(parse_recharge_amount("1,000.5"), Some(100050));
        assert_eq!(parse_recharge_amount("0"), None);
        assert_eq!(parse_recharge_amount("-5"), None);
        assert_eq!(parse_recharge_amount("abc"), None);
    }

    #[test]
    fn withdrawal_parser_extracts_cents_and_address() {
        assert_eq!(
            parse_withdraw_input("$10 T1234567890123456789012345678901234"),
            Some((1000, "T1234567890123456789012345678901234".into()))
        );
        assert_eq!(parse_withdraw_input("10"), None);
        assert_eq!(parse_withdraw_input("0 T123"), None);
    }

    #[test]
    fn withdrawal_chain_detection_keeps_supported_formats() {
        let tron = format!("T{}", "1".repeat(33));
        assert_eq!(withdrawal_chain_for_address(&tron), Some("TRC20"));
        let ton_raw = format!("0:{}", "a".repeat(64));
        assert_eq!(withdrawal_chain_for_address(&ton_raw), Some("TON"));
        let ton_b64 = "A".repeat(48);
        assert_eq!(withdrawal_chain_for_address(&ton_b64), Some("TON"));
        assert_eq!(withdrawal_chain_for_address("bad"), None);
    }
}
