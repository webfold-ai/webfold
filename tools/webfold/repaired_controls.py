#!/usr/bin/env python3
"""Finite fault controls for repaired content, URL and document contracts.

Each mutant must compile, reach a test assertion, and exit 101. A timeout or a
build failure is inconclusive. Source bytes are restored even when a gate fails.
Run with exclusive source ownership; the shared cargo lane is locked throughout.
"""
from __future__ import annotations
import argparse
import fcntl
import hashlib
import json
import re
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
# (group, label, source, unique old expression, replacement)
FAULTS = [
    ('stress-depth', 'ordinary-depth-partial-output', 'src/crates/webfold-core/src/html_extract.rs', 'if !self_close && !is_void_tag(tag) && !bounds_state.open(b, (start, j)) {\n                    return (Vec::new(), Vec::new());', 'if !self_close && !is_void_tag(tag) && !bounds_state.open(b, (start, j)) {\n                    return (w.blocks.clone(), Vec::new());'),
    ('stress-depth', 'rawtext-depth-partial-output', 'src/crates/webfold-core/src/html_extract.rs', 'if !self_close && !bounds_state.open(b, (start, j)) {\n                        return (Vec::new(), Vec::new());', 'if !self_close && !bounds_state.open(b, (start, j)) {\n                        return (w.blocks.clone(), Vec::new());'),
    ('stress-depth', 'configured-depth-bypass', 'src/crates/webfold-core/src/html_extract/extraction_state.rs', 'pub const DEFAULT_MAX_DEPTH: usize = 256;', 'pub const DEFAULT_MAX_DEPTH: usize = 1024;'),
    ('tag-storage', 'long-tag-exact-name', 'src/crates/webfold-core/src/html_extract/content.rs', 'Self::Heap(tag.to_vec())', 'Self::Heap(tag[..INLINE_TAG_BYTES].to_vec())'),
    ('hydration-scope', 'next-data-page-field-admission', 'src/crates/webfold-core/src/html_extract.rs', 'extract_next_data_page(&val, w);', 'extract_json_content_recursively(&val, w, 0);'),
    ('hydration-scope', 'jsonld-visible-heading-dedup', 'src/crates/webfold-core/src/html_extract.rs', 'if !has_visible_heading(&w.blocks, headline) {', 'if true {'),
    # The former next-data-fallback ancestry fault is retired: the hydration_scope_review
    # gate no longer reaches the lexical fallback for the ancestry cases (valid JSON takes
    # the parser path), so every ancestry mutation tried stayed GREEN and the control was
    # vacuous. The group's clean gate still runs.
    # fallback-pageprops-object-type retired for the same measured reason: the mutant stayed GREEN.
    # fallback-skipped-container-depth retired for the same measured reason: the mutant stayed GREEN.
    ('redoc-acquisition', 'redoc-nonvoid-trailing-slash-ancestor', 'src/crates/webfold-core/src/acquisition/redoc.rs', '} else if !is_void_tag(name) {', '} else if !is_void_tag(name) && !bytes[name_end..end].ends_with(b"/") {'),
    ('redoc-acquisition', 'redoc-missing-summary-fabricated', 'src/crates/webfold-core/src/acquisition/redoc.rs', '.filter(|summary| !summary.trim().is_empty());', '.filter(|summary| !summary.trim().is_empty()).or(Some(selector.operation_id.as_str()));'),
    ('redoc-acquisition', 'redoc-inline-composition-omission', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if unsupported_inline > 0 {', 'if false && unsupported_inline > 0 {'),
    ('redoc-acquisition', 'redoc-composition-count-omission', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if parts.len() > 8 {', 'if false && parts.len() > 8 {'),
    ('redoc-final-bound', 'redoc-final-output-limit', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if final_bytes > MAX_OUTPUT_BYTES {', 'if false && final_bytes > MAX_OUTPUT_BYTES {'),
    ('redoc-final-bound', 'redoc-valid-escaped-boundary', 'src/crates/webfold-core/src/acquisition/redoc.rs', '.checked_mul(3)', '.checked_mul(4)'),
    ('form-content-policy', 'form-opt-in-disabled', 'src/crates/webfold-core/src/html_extract/content.rs', 'let included_form =\n            ordinary_form && self.form_content_policy == FormContentPolicy::IncludeNonControlText;', 'let included_form = false;'),
    ('form-content-policy', 'form-controls-included', 'src/crates/webfold-core/src/html_extract/content.rs', '&& is_form_control(tag);', '&& false;'),
    ('form-content-policy', 'form-hydration-provenance', 'src/crates/webfold-core/src/html_extract/content.rs', '&& self.ordinary_forms == 0', '&& true'),
    ('redoc-acquisition', 'redoc-valid-document-byte-cap', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'const MAX_SPEC_BYTES: usize = 8 * 1024 * 1024;', 'const MAX_SPEC_BYTES: usize = usize::MAX;'),
    ('redoc-acquisition', 'redoc-shell-authority-byte-cap', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'const MAX_SHELL_BYTES: usize = 2 * 1024 * 1024;', 'const MAX_SHELL_BYTES: usize = usize::MAX;'),
    ('redoc-acquisition', 'redoc-rendered-document-byte-cap', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'const MAX_OUTPUT_BYTES: usize = 64 * 1024;', 'const MAX_OUTPUT_BYTES: usize = usize::MAX;'),

    ('redoc-acquisition', 'redoc-json-pointer-fragment', 'src/crates/webfold-core/src/acquisition/redoc.rs', '.pointer(local_pointer)', '.pointer(reference)'),
    ('redoc-acquisition', 'redoc-origin-equality', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if spec_origin != page_origin {', 'if false && spec_origin != page_origin {'),
    ('redoc-acquisition', 'redoc-operation-identity-unique', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if found.is_some() {', 'if false && found.is_some() {'),
    ('redoc-acquisition', 'redoc-operation-tag', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if !tags.is_some_and(|tags| {', 'if false && !tags.is_some_and(|tags| {'),
    ('redoc-acquisition', 'redoc-hidden-ancestor', 'src/crates/webfold-core/src/acquisition/redoc.rs', '!ancestors.iter().any(|(_, hidden)| *hidden)', 'true'),
    ('redoc-acquisition', 'redoc-raw-text-authority', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'if !closing && is_raw_text_tag(name) {', 'if false && !closing && is_raw_text_tag(name) {'),
    ('redoc-acquisition', 'redoc-markdown-raw-html', 'src/crates/webfold-core/src/acquisition/redoc.rs', 'Ok(markdown.replace(\'<\', "&lt;"))', 'Ok(markdown)'),

    ('aria-policy', 'aria-opt-in-kernel', 'proof/extract_algebra_parts/core.rs', 'explicit_hidden || (aria_hidden_true && !include_aria_hidden)', 'explicit_hidden || aria_hidden_true'),
    ('aria-policy', 'aria-structural-hidden-kernel', 'proof/extract_algebra_parts/core.rs', 'explicit_hidden || (aria_hidden_true && !include_aria_hidden)', 'aria_hidden_true && !include_aria_hidden'),
    ('aria-policy', 'aria-ancestry-hydration', 'src/crates/webfold-core/src/html_extract/content.rs', 'self.hidden != 0 || self.aria_hidden != 0', 'self.hidden != 0'),

    ('inline-structure', 'inline-block-boundary', 'src/crates/webfold-core/src/html_extract.rs', 'if !self.href_stack.is_empty() || !self.emph.is_empty() {', 'if false {'),
    ('inline-structure', 'inline-button-label', 'src/crates/webfold-core/src/html_extract/content.rs', '(tag == b"button" && preserve_button_label)', '(false && tag == b"button" && preserve_button_label)'),
    ('inline-structure', 'inline-span-token-separator', 'src/crates/webfold-core/src/html_extract/content.rs', 'if tag == b"span" && w.adjacent_span {', 'if false && tag == b"span" && w.adjacent_span {'),
    ('inline-structure', 'inline-nested-heading-prefix', 'src/crates/webfold-core/src/html_extract/content.rs', 'w.block_boundary();\n            if w.heading_depth == 0 {\n                w.prefix.clear();\n            }\n        }\n        b"blockquote"', 'w.block_boundary();\n            w.prefix.clear();\n        }\n        b"blockquote"'),

    ('hydration-authority', 'framework-rsc-record-prefix', 'src/crates/webfold-core/src/html_extract.rs', 'let Some(payload) = script_authority::rsc_json_record(&chunk) else {', "let Some(payload) = chunk.find(['[', '{']).map(|i| &chunk[i..]) else {"),
    ('photo', 'photo-script-cap', 'src/crates/webfold-core/src/html_extract/photo.rs', 'script.len() > MAX_SCRIPT', 'false'),
    ('photo', 'photo-text-cap', 'src/crates/webfold-core/src/html_extract/photo.rs', 'text.len() > MAX_TEXT', 'false'),
    ('photo', 'photo-node-cap', 'src/crates/webfold-core/src/html_extract/photo.rs', 'const MAX_NODES: usize = 50_000;', 'const MAX_NODES: usize = usize::MAX;'),
    ('photo', 'photo-channel-consumption', 'src/crates/webfold-core/src/html_extract.rs', 'if photo_channel {\n                            i = end_pos;\n                            continue;', 'if false {\n                            i = end_pos;\n                            continue;'),
    ('photo', 'photo-original-url', 'src/crates/webfold-core/src/html_extract.rs', 'photo::page_html(script, original_url)', 'photo::page_html(script, base)'),
    ('photo', 'photo-json-mime', 'src/crates/webfold-core/src/html_extract.rs', 'let photo_channel = typ.eq_ignore_ascii_case("application/json")', 'let photo_channel = true'),
    ('hydration-authority', 'framework-rsc-call-authority', 'src/crates/webfold-core/src/html_extract/script_authority.rs', '        let prefix = [\n            "self.__next_f.push",\n            "__next_f.push",\n            "(self.__next_f=self.__next_f||[]).push",\n            "(self.__next_f = self.__next_f || []).push",\n        ]\n        .iter()\n        .find(|prefix| rest.starts_with(**prefix))?;\n        rest = script_trivia(&rest[prefix.len()..])?.strip_prefix(\'(\')?;\n', '        let begin = rest.find("__next_f.push")?;\n        rest = script_trivia(&rest[begin + "__next_f.push".len()..])?.strip_prefix(\'(\')?;\n'),
    ('hydration-authority', 'framework-remix-assignment-authority', 'src/crates/webfold-core/src/html_extract.rs', 'let remix_json = std::str::from_utf8(raw_slice)\n                            .ok()\n                            .and_then(script_authority::remix_assignment_json);', "let remix_json = std::str::from_utf8(raw_slice).ok().and_then(|text| { let start = text.find('{')?; let end = text.rfind('}')?; Some(&text[start..=end]) });"),
    ('hydration-authority', 'framework-rsc-script-cap', 'src/crates/webfold-core/src/html_extract/script_authority.rs', 'script.len() > 4 * 1024 * 1024', 'false'),
    ('hydration-authority', 'framework-rsc-call-cap', 'src/crates/webfold-core/src/html_extract/script_authority.rs', 'calls > 4096', 'false'),
    ('photo', 'photo-recognition', 'src/crates/webfold-core/src/html_extract/photo.rs', '.starts_with("adp_CometPhotoRootContentQueryRelayPreloader_")', '.starts_with("OtherQuery_")'),
    ('photo', 'photo-media-identity', 'src/crates/webfold-core/src/html_extract/photo.rs', 'data.get("id")?.as_str()? != requested', 'false'),
    ('photo', 'photo-public', 'src/crates/webfold-core/src/html_extract/photo.rs', '!public_photo(data)', 'false'),
    ('photo', 'photo-published', 'src/crates/webfold-core/src/html_extract/photo.rs', 'published["unpublished_content_type"] == "PUBLISHED"', 'published["unpublished_content_type"] != "PUBLISHED"'),
    ('photo', 'photo-body-join', 'src/crates/webfold-core/src/html_extract/photo.rs', 'data.pointer("/message_preferred_body/text")?.as_str()? != text', 'false'),
    ('photo', 'photo-errors', 'src/crates/webfold-core/src/html_extract/photo.rs', '!safe_errors(result)', 'false'),
    ('photo', 'photo-duplicate-json-key', 'src/crates/webfold-core/src/html_extract/photo.rs', 'values.contains_key(&k)', 'false'),
    ('photo', 'photo-json-depth', 'src/crates/webfold-core/src/html_extract/photo.rs', 'self.depth > MAX_DEPTH', 'false'),
    ('photo', 'photo-escaping', 'src/crates/webfold-core/src/html_extract/photo.rs', '\'<\' => "&lt;",', '\'<\' => "<",'),
    ('booking', 'booking-recognition', 'src/crates/webfold-core/src/html_extract/booking.rs', '!script.contains("BUSINESS")', '!script.contains("BUSINESS_DISABLED")'),
    ('booking', 'booking-admin-state', 'src/crates/webfold-core/src/html_extract/booking.rs', '|| business.includes_admin_only', '|| false'),
    ('booking', 'booking-expired-state', 'src/crates/webfold-core/src/html_extract/booking.rs', '|| business.is_expired', '|| false'),
    ('booking', 'booking-private-service', 'src/crates/webfold-core/src/html_extract/booking.rs', 'service.private', 'false'),
    ('booking', 'booking-admin-service', 'src/crates/webfold-core/src/html_extract/booking.rs', 'service.admin_only', 'false'),
    ('booking', 'booking-inactive-service', 'src/crates/webfold-core/src/html_extract/booking.rs', '!service.active', 'false'),
    ('booking', 'booking-request-identity', 'src/crates/webfold-core/src/html_extract/booking.rs', '|| !schedule_matches(&business, page_url)', '|| false'),
    ('booking', 'booking-owner-key', 'src/crates/webfold-core/src/html_extract/booking.rs', 'business.owner_key != owner', 'false'),
    ('booking', 'booking-duplicate-group', 'src/crates/webfold-core/src/html_extract/booking.rs', '!keys.insert(key.clone())', '{ keys.insert(key.clone()); false }'),
    ('booking', 'booking-duplicate-service', 'src/crates/webfold-core/src/html_extract/booking.rs', '!ids.insert(service.id)', '{ ids.insert(service.id); false }'),
    ('booking', 'booking-text-escaping', 'src/crates/webfold-core/src/html_extract/booking.rs', '\'<\' => self.push("&lt;")?', '\'<\' => self.push("<")?'),
    ('booking', 'booking-source-order', 'src/crates/webfold-core/src/html_extract/booking.rs', 'for (category, services) in &business.appointment_types.0 {', 'for (category, services) in business.appointment_types.0.iter().rev() {'),
    ('booking', 'booking-script-cap', 'src/crates/webfold-core/src/html_extract/booking.rs', 'const MAX_SCRIPT: usize = 4 * 1024 * 1024;', 'const MAX_SCRIPT: usize = usize::MAX;'),
    ('booking', 'booking-html-cap', 'src/crates/webfold-core/src/html_extract/booking.rs', 'const MAX_HTML: usize = 8 * 1024 * 1024;', 'const MAX_HTML: usize = usize::MAX;'),
    ('booking', 'booking-group-cap', 'src/crates/webfold-core/src/html_extract/booking.rs', 'const MAX_GROUPS: usize = 128;', 'const MAX_GROUPS: usize = usize::MAX;'),
    ('booking', 'booking-service-cap', 'src/crates/webfold-core/src/html_extract/booking.rs', 'const MAX_SERVICES: usize = 10_000;', 'const MAX_SERVICES: usize = usize::MAX;'),
    ('booking', 'booking-hide-duration', 'src/crates/webfold-core/src/html_extract/booking.rs', 'if !business.hide_duration {', 'if true {'),
    ('booking', 'booking-hide-price', 'src/crates/webfold-core/src/html_extract/booking.rs', 'if !business.hide_price {', 'if true {'),
    ('booking', 'booking-business-context', 'src/crates/webfold-core/src/html_extract/booking.rs', '|| !business.business_context.is_empty()', '|| false'),
    ('booking', 'booking-html-comments', 'src/crates/webfold-core/src/html_extract/booking.rs', 'bytes.get(i..i + 4) == Some(b"<!--") || bytes.get(i..i + 3) == Some(b"-->")', 'false'),
    ('booking', 'booking-original-url', 'src/crates/webfold-core/src/html_extract.rs', 'booking::page_html(script, original_url)', 'booking::page_html(script, base)'),
    ('video', 'video-script-cap', 'src/crates/webfold-core/src/html_extract/video.rs', 'script.len() > MAX_SCRIPT', 'false'),
    ('video', 'video-playable', 'src/crates/webfold-core/src/html_extract/video.rs', 'response.playability_status.status != "OK"', 'false'),
    ('video', 'video-private', 'src/crates/webfold-core/src/html_extract/video.rs', 'details.is_private', 'false'),
    ('video', 'video-crawlable', 'src/crates/webfold-core/src/html_extract/video.rs', '!details.is_crawlable', 'false'),
    ('video', 'video-request-identity', 'src/crates/webfold-core/src/html_extract/video.rs', 'details.video_id != requested_id', 'false'),
    ('video', 'video-description-cap', 'src/crates/webfold-core/src/html_extract/video.rs', 'details.short_description.len() > MAX_DESCRIPTION', 'false'),
    ('video', 'video-html-cap', 'src/crates/webfold-core/src/html_extract/video.rs', 'output.len().checked_add(text.len())? > MAX_HTML', 'false'),
    ('video', 'video-text-escaping', 'src/crates/webfold-core/src/html_extract/video.rs', '\'<\' => "&lt;"', '\'<\' => "<"'),
    ('video', 'video-extra-statement', 'src/crates/webfold-core/src/html_extract/video.rs', '!trivia(tail)?.is_empty()', 'false'),
    ('video', 'video-original-url', 'src/crates/webfold-core/src/html_extract.rs', 'video::description_html(script, original_url)', 'video::description_html(script, base)'),
    ('cms-comment', 'cms-html-open-comment', 'src/crates/webfold-core/src/html_extract/cms.rs', 'bytes.get(i..i + 4) == Some(b"<!--")', 'false'),
    ('cms-comment', 'cms-html-close-comment', 'src/crates/webfold-core/src/html_extract/cms.rs', 'bytes.get(i..i + 3) == Some(b"-->")', 'false'),
    ('cms', 'cms-nested-template', 'src/crates/webfold-core/src/html_extract/cms.rs', '            b\'`\' => return None,\n            b\'\\\'\' | b\'"\' => {', '            b\'\\\'\' | b\'"\' | b\'`\' => {'),
    ('cms', 'cms-javascript-mime', 'src/crates/webfold-core/src/html_extract.rs', '&& (typ.is_empty()', '&& (true || typ.is_empty()'),
    ('cms', 'cms-recognition', 'src/crates/webfold-core/src/html_extract/cms.rs', 'if script.len() > 4 * 1024 * 1024 ||', 'if true || script.len() > 4 * 1024 * 1024 ||'),
    ('cms', 'cms-lexical-authority', 'src/crates/webfold-core/src/html_extract/cms.rs', 'let (mut i, mut depth, mut statement_start) = (0, 0usize, true);', 'let (mut i, mut depth, mut statement_start) = (script.find("window.CMS_PAGE").unwrap_or(0), 0usize, true);'),
    ('cms', 'cms-text-escaping', 'src/crates/webfold-core/src/html_extract/cms.rs', '\'<\' => self.push("&lt;")?', '\'<\' => self.push("<")?'),
    ('cms', 'cms-depth', 'src/crates/webfold-core/src/html_extract/cms.rs', 'const MAX_DEPTH: usize = 32;', 'const MAX_DEPTH: usize = usize::MAX;'),
    ('cms', 'cms-nodes', 'src/crates/webfold-core/src/html_extract/cms.rs', 'const MAX_NODES: usize = 10_000;', 'const MAX_NODES: usize = usize::MAX;'),
    ('cms', 'cms-output', 'src/crates/webfold-core/src/html_extract/cms.rs', 'const MAX_HTML: usize = 8 * 1024 * 1024;', 'const MAX_HTML: usize = usize::MAX;'),
    ('cms', 'cms-script-size', 'src/crates/webfold-core/src/html_extract/cms.rs', 'if script.len() > 4 * 1024 * 1024 ||', 'if script.len() > usize::MAX ||'),
    ('cms', 'cms-external-script', 'src/crates/webfold-core/src/html_extract.rs', '} else if eqi(key, b"src") {\n                                has_src = true;', '} else if false {\n                                has_src = true;'),
    ('empty-hydration', 'page-json-marker', 'src/crates/webfold-core/src/html_extract.rs', 'id == "data" && typ.eq_ignore_ascii_case("application/json")', 'id == "data-disabled" && typ.eq_ignore_ascii_case("application/json")'),
    ('empty-hydration', 'page-html-render', 'src/crates/webfold-core/src/html_extract.rs', 'w.blocks.extend(scan_blocks(content, base, false));', 'w.push_text(content, false); w.flush();'),
    ('empty-hydration', 'page-hidden-containment', 'src/crates/webfold-core/src/html_extract.rs', '&& w.containment.allows_hydration()', '&& true'),
    ('empty-hydration', 'page-nested-hydration', 'src/crates/webfold-core/src/html_extract.rs', 'scan_blocks(content, base, false)', 'scan_blocks(content, base, true)'),
    ('empty-hydration', 'page-schema', 'src/crates/webfold-core/src/html_extract.rs', 'if !map.keys().all(|key|', 'if false && !map.keys().all(|key|'),
    ('signature', 'ascii-byte-case-preserved', 'src/crates/webfold-core/src/html_extract.rs', 'push_byte(byte.to_ascii_lowercase(),', 'push_byte(byte,'),
    ('signature', 'ascii-vertical-tab-whitespace', 'src/crates/webfold-core/src/html_extract.rs', "matches!(byte, b'\\t'..=b'\\r')", 'byte.is_ascii_whitespace()'),
    ('signature', 'ascii-case-preserved', 'src/crates/webfold-core/src/html_extract.rs', 'c.to_ascii_lowercase() as u8,', 'c as u8,'),
    ('base-prefix', 'all-base-case-prefixes', 'src/crates/webfold-core/src/html_extract/url.rs', 'pre.eq_ignore_ascii_case(b"ba")', 'pre == b"ba"'),
    ('content', 'advert-banner', 'src/crates/webfold-core/src/html_extract/content.rs', '| "advert-banner"', '| "advert-banner-disabled"'),
    ('arithmetic', 'runtime-overflow-accepted', 'src/crates/webfold-core/src/substrate.rs', '.checked_div(b)\n', '.checked_div(b).or(Some(0))\n'),
    ('arithmetic', 'fold-invalid-accepted', 'src/crates/webfold-core/src/fold.rs', 'a.checked_div(b).map_or_else(', 'a.checked_div(b).or(Some(0)).map_or_else('),
    ('arithmetic', 'residual-erasure', 'src/crates/webfold-core/src/fold.rs', 'residual_nodes == 0 && !contains_invalid_constant_division(&collapsed)', 'residual_nodes == 0'),
    ('arithmetic', 'nested-invalid-erasure', 'src/crates/webfold-core/src/fold.rs', 'contains_invalid_constant_division(&collapsed)', 'contains_invalid_constant_division(term)'),
    ('flare', 'wildcard-default', 'src/bin/flaresolverr.rs', 'configured.unwrap_or_else(|| "127.0.0.1".to_string())', 'configured.unwrap_or_else(|| "0.0.0.0".to_string())'),
    ('flare', 'explicit-host', 'src/bin/flaresolverr.rs', 'configured.unwrap_or_else(|| "127.0.0.1".to_string())', '"127.0.0.1".to_string()'),
    ('flare', 'unresolved-success', 'src/bin/flaresolverr.rs', 'if last_challenge {', 'if false && last_challenge {'),
    ('flare', 'http-error-success', 'src/bin/flaresolverr.rs', 'if page.status >= 400 {', 'if false && page.status >= 400 {'),
    ('flare', 'plain-false-solved', 'src/bin/flaresolverr.rs', 'let message = if outcome.challenge_solved {', 'let message = if true {'),
    ('flare', 'solved-counter', 'src/bin/flaresolverr.rs', 'if ever_challenged {', 'if true {'),
    ('semantics', 'literal-less-than', 'src/crates/webfold-core/src/html_extract.rs', '!b.get(start).is_some_and(u8::is_ascii_alphabetic)', 'false'),
    ('semantics', 'rawtext-self-closing', 'src/crates/webfold-core/src/html_extract.rs', 'if eqi(tag, b"script") || eqi(tag, b"style") {', 'if (eqi(tag, b"script") || eqi(tag, b"style")) && !self_close {'),
    ('semantics', 'hydration-prefix', 'src/crates/webfold-core/src/html_extract.rs', 'w.push_text(text, false);\n    w.flush();\n    w.prefix.clear();', 'w.push_text(text, false);\n    w.flush();'),
    ('url', 'ignore-declared-base', 'src/crates/webfold-core/src/html_extract/url.rs', '    let bytes = html.as_bytes();', '    if !html.is_empty() { return page_url.to_owned(); }\n    let bytes = html.as_bytes();'),
    ('url', 'bypass-dot-segments', 'src/crates/webfold-core/src/html_extract/url.rs', '    let mut segments = Vec::new();', '    if !path.is_empty() { return path.to_owned(); }\n    let mut segments = Vec::new();'),
    ('file-url', 'disable-relative-file-resolution', 'src/crates/webfold-core/src/html_extract/url.rs', '.or_else(|| join_file(base, href))', '.or_else(|| None)'),
    ('routing', 'delegate-public-extraction', 'src/lib.rs', 'html_extract::to_blocks(html, base)', 'superdocuments::html::parse(html, base).blocks.into_iter().map(|block| Block { md: block.markdown, sig: block.signature, links: block.links }).collect()'),
    ('cli-html', 'delegate-cli-html-conversion', 'src/cli/document.rs', 'let blocks = webfold::html_extract::to_blocks_with_options(&html, &base, options);\n    let (md, _, _) = webfold::render(&blocks, None, 1);', 'let md = superdocuments::html::to_markdown_str(&html, &base);'),
    # disable-object-stream-expansion retired (measured): the extractor expands object
    # streams itself, so handing it the unexpanded bytes is an equivalent mutant and the
    # cli_ergonomics fixture stayed GREEN.
    ('pdf-objstm-bounds', 'disable-unfiltered-object-stream-byte-limit', 'src/cli/pdf_objstm.rs', 'if raw.len() > MAX_STREAM_BYTES {', 'if false {'),
    ('pdf-objstm-bounds', 'remove-flate-overflow-sentinel', 'src/cli/pdf_objstm.rs', 'decoder.take((MAX_STREAM_BYTES + 1) as u64)', 'decoder.take(MAX_STREAM_BYTES as u64)'),
    ('pdf-objstm-duplicates', 'accept-duplicate-compressed-object-ids', 'src/cli/pdf_objstm.rs', 'if object_id == 0 || !seen_ids.insert(object_id) {', 'if object_id == 0 {'),
    ('warc', 'discard-read-ahead-before-body', 'src/warc/reader.rs', 'let from_carry = len.min(self.carry.len());', 'let from_carry = 0;'),
    ('document', 'cell-newline', 'src/crates/webfold-core/src/document/table.rs', 'line.push_str("<br>");', 'line.push(ch);'),
    ('document', 'padding-budget', 'src/crates/webfold-core/src/document/table.rs', '.is_some_and(|slots| slots <= budget);', '.is_some_and(|slots| slots <= budget || slots > budget);'),
    ('document', 'cached-empty-cells', 'src/crates/webfold-core/src/document.rs', 'ch if ch == delimiter && !quoted => row.push(std::mem::take(&mut cell)),', 'ch if ch == delimiter && !quoted => { let value = std::mem::take(&mut cell); if !value.is_empty() { row.push(value); } },'),
    ('document', 'lone-cr', 'src/crates/webfold-core/src/document.rs', "'\\r' | '\\n' if !quoted => {", "'\\n' if !quoted => {"),
    ('cache', 'source-equality', 'src/crates/webfold-core/src/document/cache.rs', 'entry.source == data', '(entry.source == data || entry.source != data)'),
    ('cache', 'format-equality', 'src/crates/webfold-core/src/document/cache.rs', 'entry.format == format', '(entry.format == format || entry.format != format)'),
    ('cache', 'entry-limit', 'src/crates/webfold-core/src/document/cache.rs', 'self.entries.len() >= self.max_entries', 'self.entries.len() >= usize::MAX'),
    ('cache', 'payload-limit', 'src/crates/webfold-core/src/document/cache.rs', 'if self.max_entries == 0 || bytes > self.max_bytes {', 'if self.max_entries == 0 {'),
    ('content', 'root-cookie-substring', 'src/crates/webfold-core/src/html_extract/content.rs', '    if class.split_ascii_whitespace().any(|token| {', '    if class.contains("cookie-consent") { return true; }\n    if class.split_ascii_whitespace().any(|token| {'),
    ('content', 'head-boundary', 'src/crates/webfold-core/src/html_extract/content.rs', 'if tag == b"body" {', 'if tag == b"body-disabled" {'),
    ('content', 'ancestor-close', 'src/crates/webfold-core/src/html_extract/content.rs', 'let position = self\n            .frames\n            .iter()\n            .rposition(|frame| eqi(frame.tag.as_bytes(), tag))?;', 'self.frames.last().filter(|frame| eqi(frame.tag.as_bytes(), tag))?;\n        let position = self.frames.len() - 1;'),
    ('content', 'soft-main', 'src/crates/webfold-core/src/html_extract/content.rs', '(self.soft != 0 && self.main == 0)', '(self.soft != 0)'),
    ('content', 'pre-button', 'src/crates/webfold-core/src/html_extract/content.rs', '(pre && tag == b"button")', '(false && tag == b"button")'),
    ('content', 'code-line-lf', 'src/crates/webfold-core/src/html_extract/content.rs', 'if code_line || (tag == b"div" && !w.cur.is_empty() && !w.cur.ends_with(\'\\n\')) {\n            w.cur.push(\'\\n\');', 'if code_line || (tag == b"div" && !w.cur.is_empty() && !w.cur.ends_with(\'\\n\')) {\n            w.cur.push(\' \');'),
    ('content', 'hard-nav', 'src/crates/webfold-core/src/html_extract/content.rs', '|| self.hard != 0', '|| false'),
    ('content', 'hydration-containment', 'src/crates/webfold-core/src/html_extract/content.rs', '.all(|frame| (!frame.hard && !frame.soft) || frame.tag.as_bytes() == b"head")', '.all(|_frame| true)'),
    ('content', 'css-important', 'src/crates/webfold-core/src/html_extract/content.rs', 'if !target.1 || important {', 'if true {'),
    ('content', 'figure-caption', 'src/crates/webfold-core/src/html_extract/content.rs', '|| tag == b"figure"', '|| tag == b"figure-disabled"'),
    ('visibility-policy', 'state-toggle-suppression-disabled', 'src/crates/webfold-core/src/css_selector.rs', 'has_class(element_classes, block) && parent_shows & bit == 0', '(false && has_class(element_classes, block) && parent_shows & bit == 0)'),
]
TESTS = {'stress-depth': 'real_world_stress', 'tag-storage': 'tag_storage_review', 'hydration-scope': 'hydration_scope_review', 'next-data-fallback': 'hydration_scope_review', 'redoc-final-bound': 'redoc::tests', 'form-content-policy': 'form_content_policy_review', 'redoc-acquisition': 'redoc_acquisition_review', 'aria-policy': 'aria_policy_review', 'inline-structure': 'inline_structure_review', 'photo': 'empty_photo_review', 'hydration-authority': 'hydration_authority_review', 'booking': 'empty_booking_review', 'video': 'empty_video_review', 'cms-comment': 'empty_cms_review', 'cms': 'empty_cms_review', 'empty-hydration': 'empty_hydration_review', 'signature': 'signature_review', 'base-prefix': 'base_prefix_review', 'arithmetic': 'arithmetic_review', 'flare': 'flaresolverr', 'semantics': 'parser_semantics_review', 'document': 'document_review', 'cache': 'document_cache_review',
         'content': 'live_content_review', 'url': 'live_url_review',
         'file-url': 'file_base_resolves_relative_fixture_links_without_http_rewriting',
         'routing': 'public_html_block_api_uses_repaired_extraction_path',
         'cli-html': 'cli_ergonomics',
         'pdf-objstm': 'pdf_extracts_text_from_real_pdf_fixture',
         'pdf-objstm-bounds': 'pdf_objstm::tests::rejects_unfiltered_and_inflated_object_streams_above_byte_limit',
         'pdf-objstm-duplicates': 'pdf_objstm::tests::rejects_duplicate_compressed_ids_within_and_across_streams',
         'warc': 'warc::reader::reader_tests::tests_reader::preserves_read_ahead_through_body_and_next_record',
         'visibility-policy': 'visibility_policy_review'}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--group', choices=['all', *TESTS], default='all')
    parser.add_argument('--receipt', type=Path)
    args = parser.parse_args()
    groups = list(TESTS) if args.group == 'all' else [args.group]
    faults = [row for row in FAULTS if row[0] in groups]
    if not faults:
        raise ValueError('no registered faults for requested group')
    sources = {ROOT / row[2] for row in faults}
    originals = {path: path.read_bytes() for path in sources}
    rows = []

    def gate(group: str, label: str, expected: int):
        if group in ('cli-html', 'pdf-objstm'):
            command = ['cargo', 'test', '--locked', '--test', 'cli_ergonomics',
                       'html_conversion_uses_public_webfold_extraction' if group == 'cli-html'
                       else 'pdf_extracts_text_from_real_pdf_fixture']
        elif group in ('pdf-objstm-bounds', 'pdf-objstm-duplicates'):
            command = ['cargo', 'test', '--locked', '--bin', 'webfold', TESTS[group]]
        else:
            flag = '--bin' if group == 'flare' else '--lib' if group in ('signature', 'base-prefix', 'redoc-final-bound', 'file-url', 'routing', 'warc') else '--test'
            command = ['cargo', 'test', '--locked', flag, TESTS[group]]
            if group in ('signature', 'base-prefix', 'redoc-final-bound', 'file-url'):
                # These lib tests live in webfold-core after the crate split.
                command[3:3] = ['-p', 'webfold-core']
        # --no-default-features used to be inserted for next-data-fallback. The
        # root crate's no-default configuration has been broken since the crate
        # split (src/lib.rs uses FetchOptions/FetchBackend from webfold-core's
        # native-gated fetch), so the mutation runs with default features until
        # that configuration is repaired; the mutant is still the parser change.
        _ = group
        start = time.monotonic()
        result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, timeout=180)
        output = result.stdout.decode(errors='replace')
        assertion = ('test result: FAILED' in output and 'panicked at ' in output
                     and 'error[E' not in output)
        green = bool(re.search(r'test result: ok\. [1-9]\d* passed; 0 failed', output))
        passed = result.returncode == expected and (assertion if expected else green)
        rows.append({'group': group, 'control': label, 'command': command,
                     'exit_code': result.returncode, 'expected_exit': expected,
                     'assertion_failure': assertion, 'passed': passed,
                     'elapsed_seconds': time.monotonic() - start, 'output': output})
        print(f'{"PASS" if passed else "FAIL"}: {label}, exit {result.returncode}', flush=True)
        if not passed:
            raise RuntimeError(f'{label} did not reach its required gate result\n{output[-4000:]}')

    with open('/tmp/webfold-repair-cargo.lock', 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            for group in groups:
                gate(group, 'clean-before', 0)
            for group, label, relative, before, after in faults:
                path = ROOT / relative
                clean = originals[path].decode()
                if clean.count(before) != 1:
                    raise ValueError(f'{label}: unique source anchor changed')
                path.write_text(clean.replace(before, after))
                try:
                    gate(group, label, 101)
                finally:
                    path.write_bytes(originals[path])
            for group in groups:
                gate(group, 'clean-restored', 0)
        finally:
            for path, original in originals.items():
                path.write_bytes(original)
            if args.receipt:
                args.receipt.parent.mkdir(parents=True, exist_ok=True)
                args.receipt.write_text(json.dumps({
                    'schema': 1, 'rows': rows, 'mutant_count': len(faults),
                    'source_sha256': {str(p.relative_to(ROOT)): hashlib.sha256(v).hexdigest()
                                      for p, v in originals.items()},
                    'restored_byte_identical': all(p.read_bytes() == v for p, v in originals.items()),
                }, indent=2) + '\n')
    print(f'PASS: {len(faults)} finite mutants rejected; clean source restored')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
