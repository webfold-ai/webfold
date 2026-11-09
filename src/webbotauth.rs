//! Web Bot Auth — cryptographic request signing per `draft-ietf-webbotauth-httpsig-protocol-00`
//! (IETF Web Bot Auth WG, adopted Standards Track 2026-09-01; built on RFC 9421 HTTP Message
//! Signatures and RFC 8941 Structured Field Values). Backed in production by Cloudflare's
//! Verified Bots Program, and by Amazon/Akamai/OpenAI at the WG level.
//!
//! Scope: this signs webfold's own outbound requests with a fixed, narrow covered-component set
//! (`@authority` + the `signature-agent` dictionary member) and a fixed parameter set
//! (`created`/`expires`/`keyid`/`alg`/`tag`) — the exact shape Web Bot Auth verifiers expect for
//! bot-identity signing. It is NOT a general-purpose RFC 9421 signer for arbitrary covered
//! components or algorithms; that's out of scope for what this module exists to do.
//!
//! Crypto/encoding primitives are `hashtrinity`'s (`ed25519_*`, `sha256`, `base64`) per the
//! Ptyktos standard-library directive — no new crate for this.

use apeiron::map::hashtrinity::base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use apeiron::map::hashtrinity::crypto::{ed25519_pubkey, ed25519_sign, ed25519_verify, sha256};

/// The one tag value Web Bot Auth verifiers look for on this signature purpose.
const TAG: &str = "web-bot-auth";
/// How long a signature is valid for after `created`, in seconds. Short enough that a captured
/// signature can't be meaningfully replayed later; long enough not to fight clock skew.
const VALIDITY_SECS: u64 = 300;

/// An Ed25519 keypair used to sign outbound requests. The public half is published (as a JWK, at
/// a well-known URI on the operator's own HTTPS origin) so a receiving site can verify signatures
/// without ever needing to contact webfold directly.
#[derive(Clone)]
pub struct SigningKey {
    seed: [u8; 32],
    pubkey: [u8; 32],
}

// Manual Debug: the seed is a private key — never let it end up in a log line via `{:?}` on a
// struct that embeds this one. Only the (already-public) pubkey is safe to print.
impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SigningKey")
            .field("pubkey", &self.thumbprint())
            .field("seed", &"<redacted>")
            .finish()
    }
}

impl SigningKey {
    /// Derive a keypair from a 32-byte seed (e.g. loaded from an operator-managed secret store).
    /// Deterministic: the same seed always yields the same keypair.
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let pubkey = ed25519_pubkey(&seed);
        Self { seed, pubkey }
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.pubkey
    }

    /// RFC 7638 JWK Thumbprint for this key's Ed25519 (OKP) JWK: SHA-256 over the canonical JSON
    /// `{"crv":"Ed25519","kty":"OKP","x":"<base64url pubkey>"}` (members in lexicographic key
    /// order, no whitespace — the only two orderings RFC 7638 allows producing the same digest
    /// are irrelevant here since there are exactly three fixed keys), base64url-no-pad encoded.
    pub fn thumbprint(&self) -> String {
        let x = URL_SAFE_NO_PAD.encode(self.pubkey);
        let canonical = format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#);
        URL_SAFE_NO_PAD.encode(sha256(canonical.as_bytes()))
    }

    /// The JWK for this key, as a member of the JWKS the operator serves at
    /// `/.well-known/http-message-signatures-directory`.
    pub fn to_jwk(&self) -> String {
        let x = URL_SAFE_NO_PAD.encode(self.pubkey);
        let kid = self.thumbprint();
        format!(r#"{{"kty":"OKP","crv":"Ed25519","kid":"{kid}","x":"{x}","use":"sig"}}"#)
    }
}

/// The full JWKS document to serve verbatim at
/// `https://<operator-origin>/.well-known/http-message-signatures-directory`, media type
/// `application/http-message-signatures-directory+json`. Currently one key; multiple keys (for
/// rotation) would just extend the `keys` array — left for whenever rotation is actually needed,
/// not built speculatively now.
pub fn key_directory_json(key: &SigningKey) -> String {
    format!(r#"{{"keys":[{}]}}"#, key.to_jwk())
}

/// The three headers to attach to an outbound request: `Signature-Agent`, `Signature-Input`,
/// `Signature`. `authority` is the request's `Host`/`:authority` value (e.g. `"example.com"`);
/// `key_directory_url` is the operator's own well-known-URI location (e.g.
/// `"https://mycompany.com/.well-known/http-message-signatures-directory"`); `now_unix` is the
/// current Unix timestamp, passed in rather than read internally so this stays a pure function
/// (and testable without wall-clock coupling).
pub struct SignedHeaders {
    pub signature_agent: String,
    pub signature_input: String,
    pub signature: String,
}

pub fn sign_request(
    key: &SigningKey,
    authority: &str,
    key_directory_url: &str,
    now_unix: u64,
) -> SignedHeaders {
    const LABEL: &str = "sig1";
    let signature_agent = format!(r#"{LABEL}="{key_directory_url}""#);
    let created = now_unix;
    let expires = now_unix + VALIDITY_SECS;
    let keyid = key.thumbprint();

    // RFC 9421 §2.5 signature base: one `"<component-id>": <value>` line per covered component,
    // in order, then a final `"@signature-params": <value>` line (no trailing newline).
    let sig_params_value = format!(
        r#"("@authority" "signature-agent";key="{LABEL}");created={created};expires={expires};keyid="{keyid}";alg="ed25519";tag="{TAG}""#
    );
    let signature_base = format!(
        "\"@authority\": {authority}\n\"signature-agent\";key=\"{LABEL}\": \"{key_directory_url}\"\n\"@signature-params\": {sig_params_value}"
    );

    let sig_bytes = ed25519_sign(&key.seed, signature_base.as_bytes());
    let signature = format!(r#"{LABEL}=:{}:"#, base64_standard_encode(&sig_bytes));
    let signature_input = format!("{LABEL}={sig_params_value}");

    SignedHeaders {
        signature_agent,
        signature_input,
        signature,
    }
}

/// Byte-sequence values in RFC 8941 Structured Fields use standard (padded) base64, not
/// URL-safe — `:<base64>:` is the wire syntax for a `Signature` header member's value.
fn base64_standard_encode(bytes: &[u8]) -> String {
    use apeiron::map::hashtrinity::base64::engine::general_purpose::STANDARD;
    STANDARD.encode(bytes)
}

/// Verify a signature produced by [`sign_request`], reconstructing the exact same signature base
/// from the same inputs. This is what a receiving site would do (after fetching the JWK from
/// `key_directory_url` and checking `keyid` against it) — exposed here mainly so this module can
/// prove its own wire format round-trips, and as a reference implementation for anyone consuming
/// webfold's signed requests without an off-the-shelf Web Bot Auth verifier yet.
pub fn verify(
    pubkey: &[u8; 32],
    authority: &str,
    label: &str,
    key_directory_url: &str,
    sig_params_value: &str,
    signature_b64: &str,
) -> bool {
    let signature_base = format!(
        "\"@authority\": {authority}\n\"signature-agent\";key=\"{label}\": \"{key_directory_url}\"\n\"@signature-params\": {sig_params_value}"
    );
    let Ok(sig_bytes) = ({
        use apeiron::map::hashtrinity::base64::engine::general_purpose::STANDARD;
        STANDARD.decode(signature_b64)
    }) else {
        return false;
    };
    let Ok(sig_arr): Result<[u8; 64], _> = sig_bytes.try_into() else {
        return false;
    };
    ed25519_verify(pubkey, signature_base.as_bytes(), &sig_arr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> SigningKey {
        SigningKey::from_seed([7u8; 32])
    }

    #[test]
    fn thumbprint_is_stable_and_url_safe() {
        let key = test_key();
        let tp = key.thumbprint();
        assert!(!tp.contains('+') && !tp.contains('/') && !tp.contains('='));
        assert_eq!(tp, key.thumbprint(), "thumbprint must be deterministic");
    }

    #[test]
    fn jwk_and_directory_are_well_formed_json_with_matching_kid() {
        let key = test_key();
        let jwk = key.to_jwk();
        assert!(jwk.contains(r#""kty":"OKP""#));
        assert!(jwk.contains(r#""crv":"Ed25519""#));
        assert!(jwk.contains(&format!(r#""kid":"{}""#, key.thumbprint())));
        let dir = key_directory_json(&key);
        assert_eq!(dir, format!(r#"{{"keys":[{jwk}]}}"#));
    }

    #[test]
    fn sign_then_verify_round_trips() {
        let key = test_key();
        let authority = "example.com";
        let dir_url = "https://mycompany.com/.well-known/http-message-signatures-directory";
        let headers = sign_request(&key, authority, dir_url, 1_700_000_000);

        assert!(headers.signature_agent.starts_with(r#"sig1="https://"#));
        assert!(headers.signature_input.contains(r#"keyid=""#));
        assert!(headers.signature_input.contains(r#"tag="web-bot-auth""#));
        assert!(headers.signature.starts_with("sig1=:") && headers.signature.ends_with(':'));

        // sig_params_value is everything after "sig1=" in signature_input.
        let sig_params_value = headers.signature_input.strip_prefix("sig1=").unwrap();
        let sig_b64 = headers
            .signature
            .strip_prefix("sig1=:")
            .unwrap()
            .strip_suffix(':')
            .unwrap();

        let pubkey = key.public_key_bytes();
        assert!(verify(
            &pubkey,
            authority,
            "sig1",
            dir_url,
            sig_params_value,
            sig_b64
        ));
    }

    #[test]
    fn verify_rejects_a_tampered_authority() {
        let key = test_key();
        let dir_url = "https://mycompany.com/.well-known/http-message-signatures-directory";
        let headers = sign_request(&key, "example.com", dir_url, 1_700_000_000);
        let sig_params_value = headers.signature_input.strip_prefix("sig1=").unwrap();
        let sig_b64 = headers
            .signature
            .strip_prefix("sig1=:")
            .unwrap()
            .strip_suffix(':')
            .unwrap();

        let pubkey = key.public_key_bytes();
        // Same signature, different claimed authority -> must not verify.
        assert!(!verify(
            &pubkey,
            "evil.example",
            "sig1",
            dir_url,
            sig_params_value,
            sig_b64
        ));
    }

    #[test]
    fn verify_rejects_wrong_key() {
        let key = test_key();
        let other = SigningKey::from_seed([9u8; 32]);
        let dir_url = "https://mycompany.com/.well-known/http-message-signatures-directory";
        let headers = sign_request(&key, "example.com", dir_url, 1_700_000_000);
        let sig_params_value = headers.signature_input.strip_prefix("sig1=").unwrap();
        let sig_b64 = headers
            .signature
            .strip_prefix("sig1=:")
            .unwrap()
            .strip_suffix(':')
            .unwrap();

        assert!(!verify(
            &other.public_key_bytes(),
            "example.com",
            "sig1",
            dir_url,
            sig_params_value,
            sig_b64
        ));
    }
}
