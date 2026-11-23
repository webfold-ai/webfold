//! Coverage rows for the security family: (incumbent rule id, our finding code) pairs.

/// Pairs of (incumbent rule id, our finding code) this family covers.
pub const COVERAGE: &[(&str, &str)] = &[
    ("seomator:security-https", "SECURITY_HTTPS"),
    ("squirrelscan:security/https", "SECURITY_HTTPS"),
    (
        "seomator:security-https-redirect",
        "SECURITY_HTTP_NO_REDIRECT",
    ),
    (
        "squirrelscan:security/http-to-https",
        "SECURITY_HTTP_NO_REDIRECT",
    ),
    ("seomator:security-hsts", "SECURITY_HSTS"),
    ("squirrelscan:security/hsts", "SECURITY_HSTS"),
    ("seomator:security-csp", "SECURITY_CSP_MISSING"),
    ("squirrelscan:security/csp", "SECURITY_CSP_MISSING"),
    ("seomator:security-csp-xss", "SECURITY_CSP_WEAK"),
    ("squirrelscan:security/csp", "SECURITY_CSP_WEAK"),
    (
        "squirrelscan:security/csp-blocks-own-resources",
        "SECURITY_CSP_BLOCKS_RESOURCES",
    ),
    ("seomator:security-trusted-types", "SECURITY_TRUSTED_TYPES"),
    (
        "seomator:security-x-frame-options",
        "SECURITY_X_FRAME_OPTIONS",
    ),
    (
        "squirrelscan:security/x-frame-options",
        "SECURITY_X_FRAME_OPTIONS",
    ),
    (
        "seomator:security-x-content-type-options",
        "SECURITY_X_CONTENT_TYPE",
    ),
    (
        "squirrelscan:security/x-content-type",
        "SECURITY_X_CONTENT_TYPE",
    ),
    (
        "seomator:security-referrer-policy",
        "SECURITY_REFERRER_POLICY",
    ),
    (
        "squirrelscan:security/referrer-policy",
        "SECURITY_REFERRER_POLICY",
    ),
    (
        "seomator:security-permissions-policy",
        "SECURITY_PERMISSIONS_POLICY",
    ),
    (
        "squirrelscan:security/permissions-policy",
        "SECURITY_PERMISSIONS_POLICY",
    ),
    ("seomator:security-coop", "SECURITY_COOP"),
    (
        "seomator:security-info-disclosure",
        "SECURITY_VERSION_DISCLOSURE",
    ),
    (
        "squirrelscan:security/version-disclosure",
        "SECURITY_VERSION_DISCLOSURE",
    ),
    ("squirrelscan:security/new-tab", "SECURITY_NEW_TAB_OPENER"),
    (
        "seomator:security-external-links",
        "SECURITY_EXTERNAL_BLANK_NOREL",
    ),
    ("seomator:security-form-https", "SECURITY_FORM_HTTP"),
    ("squirrelscan:security/form-https", "SECURITY_FORM_HTTP"),
    ("seomator:security-mixed-content", "SECURITY_MIXED_CONTENT"),
    (
        "squirrelscan:security/mixed-content",
        "SECURITY_MIXED_CONTENT",
    ),
    (
        "seomator:security-protocol-relative",
        "SECURITY_PROTOCOL_RELATIVE",
    ),
    ("seomator:security-password-http", "SECURITY_PASSWORD_HTTP"),
    (
        "squirrelscan:security/password-form-get",
        "SECURITY_PASSWORD_FORM_GET",
    ),
    (
        "squirrelscan:security/form-captcha",
        "SECURITY_FORM_CAPTCHA",
    ),
    (
        "seomator:security-paste-blocking",
        "SECURITY_PASTE_BLOCKING",
    ),
    ("seomator:security-sri", "SECURITY_SRI"),
    ("squirrelscan:security/sri", "SECURITY_SRI"),
    ("seomator:security-cookie-flags", "SECURITY_COOKIE_FLAGS"),
    (
        "squirrelscan:security/cookie-flags",
        "SECURITY_COOKIE_FLAGS",
    ),
    (
        "seomator:security-cookie-lifetime",
        "SECURITY_COOKIE_LIFETIME",
    ),
    (
        "seomator:security-leaked-secrets",
        "SECURITY_LEAKED_SECRETS",
    ),
    (
        "squirrelscan:security/leaked-secrets",
        "SECURITY_LEAKED_SECRETS",
    ),
    (
        "squirrelscan:security/token-storage",
        "SECURITY_TOKEN_STORAGE",
    ),
    (
        "squirrelscan:security/exposed-files",
        "SECURITY_EXPOSED_FILES",
    ),
    ("squirrelscan:security/security-txt", "SECURITY_TXT"),
    (
        "squirrelscan:security/third-party-cookies",
        "SECURITY_THIRD_PARTY_TRACKERS",
    ),
    (
        "seomator:security-obfuscated-script",
        "INTEGRITY_OBFUSCATED_SCRIPT",
    ),
    (
        "squirrelscan:site-integrity/orphan-page",
        "INTEGRITY_ORPHAN_PAGE",
    ),
    (
        "squirrelscan:analytics/duplicate-tags",
        "ANALYTICS_DUPLICATE_TAGS",
    ),
    (
        "squirrelscan:analytics/consent-mode",
        "ANALYTICS_CONSENT_MODE",
    ),
    ("seomator:legal-cookie-consent", "LEGAL_COOKIE_CONSENT"),
    ("squirrelscan:legal/cookie-consent", "LEGAL_COOKIE_CONSENT"),
    ("squirrelscan:legal/privacy-policy", "LEGAL_PRIVACY_POLICY"),
    (
        "squirrelscan:legal/terms-of-service",
        "LEGAL_TERMS_OF_SERVICE",
    ),
];
