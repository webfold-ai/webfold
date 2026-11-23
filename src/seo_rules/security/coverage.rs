//! Coverage rows for the security family: (incumbent rule id, our finding code) pairs.

/// Pairs of (incumbent rule id, our finding code) this family covers.
pub const COVERAGE: &[(&str, &str)] = &[
    (
        "squirrelscan:analytics/gtm-present",
        "ANALYTICS_GTM_PRESENT",
    ),
    (
        "squirrelscan:security/supabase-rls",
        "SECURITY_SUPABASE_RLS_OPEN",
    ),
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
    (
        "rustyseo:mixed-content-http-resources-on-https-page",
        "SECURITY_MIXED_CONTENT",
    ),
    ("rustyseo:non-https", "SECURITY_HTTPS"),
    ("rustyseo:non-https-pages", "SECURITY_HTTPS"),
    (
        "seomator:security-brand-impersonation",
        "SECURITY_BRAND_IMPERSONATION",
    ),
    ("seomator:security-ssl-expiry", "SECURITY_TLS_CERTIFICATE"),
    ("seomator:security-ssl-protocol", "SECURITY_TLS_PROTOCOL"),
    ("seosmith:form_on_http", "SECURITY_FORM_HTTP"),
    ("seosmith:insecure_form", "SECURITY_FORM_HTTP"),
    ("seosmith:insecure_resource", "SECURITY_MIXED_CONTENT"),
    ("seosmith:http_scheme", "SECURITY_HTTP_URL_OBSERVED"),
    ("seosmith:missing_csp", "SECURITY_CSP_MISSING"),
    ("seosmith:missing_hsts", "SECURITY_HSTS"),
    ("seosmith:missing_nosniff", "SECURITY_X_CONTENT_TYPE"),
    (
        "squirrelscan:legal/subprocessor-disclosure",
        "LEGAL_SUBPROCESSOR_DISCLOSURE",
    ),
    (
        "squirrelscan:security/auth-endpoint-disclosure",
        "SECURITY_AUTH_ENDPOINT_DISCLOSURE",
    ),
    (
        "squirrelscan:security/exposed-actuator",
        "SECURITY_EXPOSED_ACTUATOR",
    ),
    (
        "squirrelscan:security/graphql-introspection",
        "SECURITY_GRAPHQL_INTROSPECTION",
    ),
    (
        "squirrelscan:security/json-sensitive-fields",
        "SECURITY_JSON_SENSITIVE_FIELDS",
    ),
    (
        "squirrelscan:security/open-redirect",
        "SECURITY_OPEN_REDIRECT",
    ),
    (
        "squirrelscan:security/tls-certificate",
        "SECURITY_TLS_CERTIFICATE",
    ),
    (
        "squirrelscan:security/unauthenticated-api",
        "SECURITY_UNAUTHENTICATED_API",
    ),
    (
        "squirrelscan:site-integrity/brand-impersonation",
        "SECURITY_BRAND_IMPERSONATION",
    ),
    (
        "squirrelscan:site-integrity/chrome-outlier",
        "INTEGRITY_CHROME_OUTLIER",
    ),
    ("squirrelscan:site-integrity/cloaking", "INTEGRITY_CLOAKING"),
    (
        "squirrelscan:site-integrity/fake-auth-overlay",
        "INTEGRITY_FAKE_AUTH_OVERLAY",
    ),
    (
        "squirrelscan:site-integrity/kit-signature",
        "INTEGRITY_KIT_SIGNATURE",
    ),
    (
        "squirrelscan:site-integrity/obfuscated-script",
        "INTEGRITY_OBFUSCATED_SCRIPT",
    ),
    (
        "squirrelscan:site-integrity/seo-doorway",
        "INTEGRITY_SEO_DOORWAY",
    ),
    (
        "squirrelscan:site-integrity/template-discontinuity",
        "INTEGRITY_TEMPLATE_DISCONTINUITY",
    ),
    ("lighthouse:is-on-https", "SECURITY_HTTPS"),
    ("lighthouse:redirects-http", "SECURITY_HTTP_NO_REDIRECT"),
    ("lighthouse:has-hsts", "SECURITY_HSTS"),
    ("lighthouse:csp-xss", "SECURITY_CSP_WEAK"),
    (
        "lighthouse:clickjacking-mitigation",
        "SECURITY_X_FRAME_OPTIONS",
    ),
    ("lighthouse:origin-isolation", "SECURITY_COOP"),
    ("lighthouse:trusted-types-xss", "SECURITY_TRUSTED_TYPES"),
    ("lighthouse:errors-in-console", "SECURITY_CONSOLE_ERRORS"),
    ("lighthouse:deprecations", "SECURITY_DEPRECATION_WARNING"),
    ("ansvisor:https", "SECURITY_HTTPS"),
    (
        "squirrelscan:security/graphql-get-mutations",
        "SECURITY_GRAPHQL_GET_MUTATION",
    ),
    (
        "squirrelscan:security/client-side-authz",
        "SECURITY_CLIENT_SIDE_AUTHZ",
    ),
    (
        "squirrelscan:site-integrity/known-malicious-url",
        "INTEGRITY_KNOWN_MALICIOUS_URL",
    ),
];
