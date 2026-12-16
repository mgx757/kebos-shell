use super::*;

const TOKEN: &str = "AbCdEfGhIjKlMnOp-_12";
const ID: &str = "00112233445566778899aabbccddeeff";
const NOW: u64 = 1_800_000_000;

fn open_at(now: u64) -> Pairing {
    let mut pairing = Pairing::default();
    pairing.open(now, TOKEN.into());
    pairing
}

fn offer(pairing: &mut Pairing, now: u64, token: &str) -> Result<u64, Refused> {
    pairing.offer(now, token, ID, &[4; 65], "iPhone", "042917".into())
}

#[test]
fn a_pairing_needs_allow_on_the_pc() {
    let mut pairing = open_at(NOW);
    let ticket = offer(&mut pairing, NOW + 5, TOKEN).unwrap();
    assert_eq!(pairing.outcome(NOW + 6, ticket), Outcome::Waiting);
    assert_eq!(
        pairing.request(NOW + 6),
        Some(&Request {
            name: "iPhone".into(),
            code: "042917".into()
        })
    );
    let allowed = pairing.allow(NOW + 10).unwrap();
    assert_eq!(allowed.device_id, ID);
    assert_eq!(allowed.public_key, vec![4; 65]);
    assert_eq!(
        pairing.outcome(NOW + 11, ticket),
        Outcome::Allowed(ID.into())
    );
    // Read once; then nothing is left, and Allow can't be pressed again.
    assert_eq!(pairing.outcome(NOW + 12, ticket), Outcome::Refused);
    assert!(pairing.allow(NOW + 12).is_none());
}

#[test]
fn a_token_that_was_not_allowed_pairs_nobody() {
    let mut pairing = open_at(NOW);
    let ticket = offer(&mut pairing, NOW + 1, TOKEN).unwrap();
    pairing.deny();
    assert_eq!(pairing.outcome(NOW + 2, ticket), Outcome::Refused);
    assert!(pairing.allow(NOW + 2).is_none());
}

#[test]
fn a_pairing_token_works_once() {
    let mut pairing = open_at(NOW);
    assert!(offer(&mut pairing, NOW + 1, TOKEN).is_ok());
    assert_eq!(offer(&mut pairing, NOW + 2, TOKEN), Err(Refused));
}

#[test]
fn a_pairing_token_expires() {
    let mut pairing = open_at(NOW);
    assert_eq!(pairing.is_open(NOW + 119), Some(NOW + 120));
    assert_eq!(offer(&mut pairing, NOW + 120, TOKEN), Err(Refused));
    assert_eq!(pairing.is_open(NOW + 120), None);
}

#[test]
fn waiting_for_the_user_ends_after_two_minutes() {
    let mut pairing = open_at(NOW);
    let ticket = offer(&mut pairing, NOW + 100, TOKEN).unwrap();
    assert_eq!(pairing.outcome(NOW + 219, ticket), Outcome::Waiting);
    assert!(pairing.request(NOW + 220).is_none());
    assert!(pairing.allow(NOW + 220).is_none());
    assert_eq!(pairing.outcome(NOW + 220, ticket), Outcome::Refused);
}

#[test]
fn nothing_pairs_before_the_user_opens_it_or_after_closing() {
    let mut pairing = Pairing::default();
    assert_eq!(offer(&mut pairing, NOW, TOKEN), Err(Refused));
    pairing.open(NOW, TOKEN.into());
    pairing.close();
    assert_eq!(offer(&mut pairing, NOW, TOKEN), Err(Refused));
}

#[test]
fn five_wrong_tokens_close_the_pairing_even_for_the_right_one() {
    let mut pairing = open_at(NOW);
    for _ in 0..MAX_WRONG_TOKENS {
        assert_eq!(
            offer(&mut pairing, NOW + 1, "wrong-token-wrong-token"),
            Err(Refused)
        );
    }
    assert_eq!(offer(&mut pairing, NOW + 2, TOKEN), Err(Refused));
    assert!(pairing.is_open(NOW + 2).is_none());
}

#[test]
fn a_token_that_differs_in_length_or_one_letter_is_wrong() {
    let mut pairing = open_at(NOW);
    assert_eq!(
        offer(&mut pairing, NOW, "AbCdEfGhIjKlMnOp-_1"),
        Err(Refused)
    );
    assert_eq!(
        offer(&mut pairing, NOW, "AbCdEfGhIjKlMnOp-_13"),
        Err(Refused)
    );
    assert!(offer(&mut pairing, NOW, TOKEN).is_ok());
}

#[test]
fn opening_again_cancels_the_phone_that_was_waiting() {
    let mut pairing = open_at(NOW);
    let ticket = offer(&mut pairing, NOW + 1, TOKEN).unwrap();
    pairing.open(NOW + 5, "another-token-another-token".into());
    assert_eq!(pairing.outcome(NOW + 6, ticket), Outcome::Refused);
    assert!(pairing.allow(NOW + 6).is_none());
}

#[test]
fn a_ticket_is_only_for_its_own_phone() {
    let mut pairing = open_at(NOW);
    let first = offer(&mut pairing, NOW, TOKEN).unwrap();
    assert_eq!(pairing.outcome(NOW, first + 1), Outcome::Refused);
    assert_eq!(pairing.outcome(NOW, first), Outcome::Waiting);
}
