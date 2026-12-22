# Third-party dependency licences

Generated from the committed lockfile with Cargo's own metadata (`cargo metadata --locked --all-features --format-version 1`)
and rendered by `tools/webfold/third_party_licenses.py`; `cargo deny --locked --all-features check licenses sources`
(cargo-deny 0.20.2) is the enforcement and exits 0 on the same lockfile.

Lockfile SHA-256 (`Cargo.lock`): `16bf1b698d40bc689d90a02761166418d596b29037c88fb5d32e1ca642fbf882`.

517 locked packages = 3 workspace members (webfold, webfold-auth, webfold-qa) + 514 third-party packages below, every feature enabled. The licence column is
each package's `license` manifest field (SPDX) as its publisher declared it; nothing is inferred. No package is copyleft-only or
non-OSI: the only copyleft string is `MIT OR Apache-2.0 OR LGPL-2.1-or-later` on `r-efi`, satisfied by its MIT and Apache-2.0
alternatives. Git sources are public repositories under github.com/webfold-ai.

Licences present (package count): MIT OR Apache-2.0 (266); MIT (75); Apache-2.0 OR MIT (35); Apache-2.0 (32); MIT/Apache-2.0 (23); Unicode-3.0 (18); Unlicense OR MIT (10); BSD-3-Clause (7); Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT (5); Apache-2.0 OR ISC OR MIT (3); Apache-2.0/MIT (3); ISC (3); BSD-2-Clause OR Apache-2.0 OR MIT (2); BSD-3-Clause OR Apache-2.0 (2); CC0-1.0 OR MIT-0 OR Apache-2.0 (2); CDLA-Permissive-2.0 (2); MIT OR Apache-2.0 OR LGPL-2.1-or-later (2); MIT OR Apache-2.0 OR Zlib (2); MIT OR Zlib OR Apache-2.0 (2); Unlicense/MIT (2); Zlib (2); Zlib OR Apache-2.0 OR MIT (2); (Apache-2.0 OR MIT) AND BSD-3-Clause (1); (MIT OR Apache-2.0) AND Apache-2.0 (1); (MIT OR Apache-2.0) AND Unicode-3.0 (1); 0BSD OR MIT OR Apache-2.0 (1); Apache-2.0 / MIT (1); Apache-2.0 AND ISC (1); Apache-2.0 AND MIT (1); Apache-2.0 OR BSL-1.0 (1); BSD-3-Clause AND MIT (1); BSD-3-Clause/MIT (1); CC0-1.0 (1); CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception (1); ISC AND (Apache-2.0 OR ISC) (1); ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) (1).

## Packages

| crate | version | licence | source |
|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | crates.io |
| aead | 0.5.2 | MIT OR Apache-2.0 | crates.io |
| aes | 0.8.4 | MIT OR Apache-2.0 | crates.io |
| aes-gcm | 0.10.3 | Apache-2.0 OR MIT | crates.io |
| ahash | 0.8.12 | MIT OR Apache-2.0 | crates.io |
| aho-corasick | 1.1.5 | Unlicense OR MIT | crates.io |
| alloc-no-stdlib | 2.0.4 | BSD-3-Clause | crates.io |
| alloc-stdlib | 0.2.4 | BSD-3-Clause | crates.io |
| android_system_properties | 0.1.6 | MIT OR Apache-2.0 | crates.io |
| anstream | 1.0.0 | MIT OR Apache-2.0 | crates.io |
| anstyle | 1.0.14 | MIT OR Apache-2.0 | crates.io |
| anstyle-parse | 1.0.0 | MIT OR Apache-2.0 | crates.io |
| anstyle-query | 1.1.5 | MIT OR Apache-2.0 | crates.io |
| anstyle-wincon | 3.0.11 | MIT OR Apache-2.0 | crates.io |
| anyhow | 1.0.104 | MIT OR Apache-2.0 | crates.io |
| apache-avro | 0.21.0 | Apache-2.0 | crates.io |
| apeiron | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/apeiron @ 1c3d4a1d |
| apeiron | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/apeiron @ 85b404b8 |
| array-init | 2.1.0 | MIT OR Apache-2.0 | crates.io |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 | crates.io |
| arrow-arith | 58.4.2 | Apache-2.0 | crates.io |
| arrow-array | 58.4.2 | Apache-2.0 AND MIT | crates.io |
| arrow-buffer | 58.4.2 | Apache-2.0 | crates.io |
| arrow-cast | 58.4.2 | Apache-2.0 | crates.io |
| arrow-data | 58.4.2 | Apache-2.0 | crates.io |
| arrow-ipc | 58.4.2 | Apache-2.0 | crates.io |
| arrow-ord | 58.4.2 | Apache-2.0 | crates.io |
| arrow-schema | 58.4.2 | Apache-2.0 | crates.io |
| arrow-select | 58.4.2 | Apache-2.0 | crates.io |
| arrow-string | 58.4.2 | Apache-2.0 | crates.io |
| as-any | 0.3.2 | MIT OR Apache-2.0 | crates.io |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 | crates.io |
| async-channel | 2.5.0 | Apache-2.0 OR MIT | crates.io |
| async-executor | 1.14.1 | Apache-2.0 OR MIT | crates.io |
| async-fs | 2.2.0 | Apache-2.0 OR MIT | crates.io |
| async-io | 2.6.0 | Apache-2.0 OR MIT | crates.io |
| async-lock | 3.4.2 | Apache-2.0 OR MIT | crates.io |
| async-process | 2.5.0 | Apache-2.0 OR MIT | crates.io |
| async-recursion | 1.2.0 | MIT OR Apache-2.0 | crates.io |
| async-signal | 0.2.14 | Apache-2.0 OR MIT | crates.io |
| async-task | 4.7.1 | Apache-2.0 OR MIT | crates.io |
| async-trait | 0.1.92 | MIT OR Apache-2.0 | crates.io |
| atoi | 2.0.0 | MIT | crates.io |
| atoi_simd | 0.18.1 | MIT OR Apache-2.0 | crates.io |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | crates.io |
| autocfg | 1.5.1 | Apache-2.0 OR MIT | crates.io |
| aws-lc-rs | 1.18.1 | ISC AND (Apache-2.0 OR ISC) | crates.io |
| aws-lc-sys | 0.45.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | crates.io |
| backon | 1.6.0 | Apache-2.0 | crates.io |
| base64 | 0.22.1 | MIT OR Apache-2.0 | crates.io |
| base64 | 0.23.1 | MIT OR Apache-2.0 | crates.io |
| bigdecimal | 0.4.11 | MIT/Apache-2.0 | crates.io |
| bimap | 0.6.3 | Apache-2.0/MIT | crates.io |
| bitflags | 1.3.2 | MIT/Apache-2.0 | crates.io |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | crates.io |
| blake3 | 1.8.7 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | crates.io |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | crates.io |
| block-padding | 0.3.3 | MIT OR Apache-2.0 | crates.io |
| blocking | 1.7.0 | Apache-2.0 OR MIT | crates.io |
| bnum | 0.12.1 | MIT OR Apache-2.0 | crates.io |
| bon | 3.10.1 | MIT OR Apache-2.0 | crates.io |
| bon-macros | 3.10.1 | MIT OR Apache-2.0 | crates.io |
| brotli | 8.0.4 | BSD-3-Clause AND MIT | crates.io |
| brotli-decompressor | 5.0.3 | BSD-3-Clause/MIT | crates.io |
| bs58 | 0.5.1 | MIT/Apache-2.0 | crates.io |
| bumpalo | 3.20.3 | MIT OR Apache-2.0 | crates.io |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | crates.io |
| byteorder | 1.5.0 | Unlicense OR MIT | crates.io |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | crates.io |
| bytes | 1.12.1 | MIT | crates.io |
| calamine | 0.36.1 | MIT | git https://github.com/webfold-ai/superdocuments @ ea1dbe57 |
| cbc | 0.1.2 | MIT OR Apache-2.0 | crates.io |
| cc | 1.5.1 | MIT OR Apache-2.0 | crates.io |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | crates.io |
| cfg_aliases | 0.2.2 | MIT | crates.io |
| chrono | 0.4.45 | MIT OR Apache-2.0 | crates.io |
| cipher | 0.4.4 | MIT OR Apache-2.0 | crates.io |
| clap | 4.6.7 | MIT OR Apache-2.0 | crates.io |
| clap_builder | 4.6.7 | MIT OR Apache-2.0 | crates.io |
| clap_derive | 4.6.7 | MIT OR Apache-2.0 | crates.io |
| clap_lex | 1.1.2 | MIT OR Apache-2.0 | crates.io |
| cmake | 0.1.58 | MIT OR Apache-2.0 | crates.io |
| codepage | 0.1.3 | Apache-2.0 OR MIT | crates.io |
| colorchoice | 1.0.5 | MIT OR Apache-2.0 | crates.io |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | crates.io |
| const-random | 0.1.18 | MIT OR Apache-2.0 | crates.io |
| const-random-macro | 0.1.16 | MIT OR Apache-2.0 | crates.io |
| constant_time_eq | 0.4.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | crates.io |
| cookie | 0.18.3 | MIT OR Apache-2.0 | crates.io |
| cookie_store | 0.21.1 | MIT OR Apache-2.0 | crates.io |
| core-foundation | 0.10.1 | MIT OR Apache-2.0 | crates.io |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 | crates.io |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | crates.io |
| core_detect | 1.0.0 | MIT/Apache-2.0 | crates.io |
| corosensei | 0.3.4 | MIT OR Apache-2.0 | crates.io |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | crates.io |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | crates.io |
| crc32fast | 1.5.2 | MIT OR Apache-2.0 | crates.io |
| crossbeam-channel | 0.5.17 | MIT OR Apache-2.0 | crates.io |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | crates.io |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | crates.io |
| crunchy | 0.2.4 | MIT | crates.io |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | crates.io |
| ctr | 0.9.2 | MIT OR Apache-2.0 | crates.io |
| darling | 0.20.11 | MIT | crates.io |
| darling | 0.24.1 | MIT | crates.io |
| darling_core | 0.20.11 | MIT | crates.io |
| darling_core | 0.24.1 | MIT | crates.io |
| darling_macro | 0.20.11 | MIT | crates.io |
| darling_macro | 0.24.1 | MIT | crates.io |
| data-encoding | 2.11.1 | MIT | crates.io |
| dbus | 0.9.12 | Apache-2.0/MIT | crates.io |
| dbus-secret-service | 4.1.0 | MIT OR Apache-2.0 | crates.io |
| debug_unsafe | 0.1.4 | MIT OR Apache-2.0 | crates.io |
| defmt | 1.1.1 | MIT OR Apache-2.0 | crates.io |
| defmt-macros | 1.1.1 | MIT OR Apache-2.0 | crates.io |
| defmt-parser | 1.0.0 | MIT OR Apache-2.0 | crates.io |
| deranged | 0.5.8 | MIT OR Apache-2.0 | crates.io |
| derive_builder | 0.20.2 | MIT OR Apache-2.0 | crates.io |
| derive_builder_core | 0.20.2 | MIT OR Apache-2.0 | crates.io |
| derive_builder_macro | 0.20.2 | MIT OR Apache-2.0 | crates.io |
| digest | 0.10.7 | MIT OR Apache-2.0 | crates.io |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | crates.io |
| dissimilar | 1.0.11 | Apache-2.0 | crates.io |
| document-features | 0.2.12 | MIT OR Apache-2.0 | crates.io |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | crates.io |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | crates.io |
| either | 1.18.0 | MIT OR Apache-2.0 | crates.io |
| encoding_rs | 0.8.42 | (Apache-2.0 OR MIT) AND BSD-3-Clause | crates.io |
| endi | 1.1.1 | MIT | crates.io |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 | crates.io |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 | crates.io |
| equivalent | 1.0.2 | Apache-2.0 OR MIT | crates.io |
| erased-serde | 0.4.10 | MIT OR Apache-2.0 | crates.io |
| errno | 0.3.14 | MIT OR Apache-2.0 | crates.io |
| event-listener | 5.4.2 | Apache-2.0 OR MIT | crates.io |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT | crates.io |
| expect-test | 1.5.1 | MIT OR Apache-2.0 | crates.io |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 | crates.io |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 | crates.io |
| fast-float2 | 0.2.4 | MIT OR Apache-2.0 | crates.io |
| fastnum | 0.7.5 | MIT OR Apache-2.0 | crates.io |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | crates.io |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | crates.io |
| filetime | 0.2.29 | MIT/Apache-2.0 | crates.io |
| find-msvc-tools | 0.1.14 | MIT OR Apache-2.0 | crates.io |
| flatbuffers | 25.12.19 | Apache-2.0 | crates.io |
| flate2 | 1.1.10 | MIT OR Apache-2.0 | crates.io |
| fnv | 1.0.7 | Apache-2.0 / MIT | crates.io |
| foldhash | 0.2.0 | Zlib | crates.io |
| foreign-types | 0.3.2 | MIT/Apache-2.0 | crates.io |
| foreign-types-shared | 0.1.1 | MIT/Apache-2.0 | crates.io |
| form_urlencoded | 1.2.2 | MIT OR Apache-2.0 | crates.io |
| fs_extra | 1.3.0 | MIT | crates.io |
| futures | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-lite | 2.6.1 | Apache-2.0 OR MIT | crates.io |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| generic-array | 0.14.7 | MIT | crates.io |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | crates.io |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | crates.io |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | crates.io |
| ghash | 0.5.1 | Apache-2.0 OR MIT | crates.io |
| gloo-timers | 0.3.0 | MIT OR Apache-2.0 | crates.io |
| glossa | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/glossa @ 5ea0ad1d |
| h2 | 0.4.20 | MIT | crates.io |
| half | 2.7.1 | MIT OR Apache-2.0 | crates.io |
| hashbrown | 0.12.3 | MIT OR Apache-2.0 | crates.io |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | crates.io |
| hashlink | 0.12.2 | MIT OR Apache-2.0 | crates.io |
| heck | 0.5.0 | MIT OR Apache-2.0 | crates.io |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 | crates.io |
| hex | 0.4.3 | MIT OR Apache-2.0 | crates.io |
| hkdf | 0.12.4 | MIT OR Apache-2.0 | crates.io |
| hmac | 0.12.1 | MIT OR Apache-2.0 | crates.io |
| http | 1.5.0 | MIT OR Apache-2.0 | crates.io |
| http-body | 1.1.0 | MIT | crates.io |
| http-body-util | 0.1.5 | MIT | crates.io |
| httparse | 1.10.1 | MIT OR Apache-2.0 | crates.io |
| hyper | 1.11.1 | MIT | crates.io |
| hyper-rustls | 0.27.10 | Apache-2.0 OR ISC OR MIT | crates.io |
| hyper-tls | 0.6.0 | MIT/Apache-2.0 | crates.io |
| hyper-util | 0.1.21 | MIT | crates.io |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 | crates.io |
| iana-time-zone-haiku | 0.1.2 | MIT OR Apache-2.0 | crates.io |
| iceberg | 0.11.0 | Apache-2.0 | crates.io |
| iceberg-catalog-rest | 0.11.0 | Apache-2.0 | crates.io |
| iceberg-property-macro | 0.11.0 | Apache-2.0 | crates.io |
| icu_collections | 2.3.0 | Unicode-3.0 | crates.io |
| icu_locale_core | 2.3.0 | Unicode-3.0 | crates.io |
| icu_normalizer | 2.3.0 | Unicode-3.0 | crates.io |
| icu_normalizer_data | 2.3.0 | Unicode-3.0 | crates.io |
| icu_properties | 2.3.0 | Unicode-3.0 | crates.io |
| icu_properties_data | 2.3.0 | Unicode-3.0 | crates.io |
| icu_provider | 2.3.1 | Unicode-3.0 | crates.io |
| ident_case | 1.0.1 | MIT/Apache-2.0 | crates.io |
| idna | 1.1.0 | MIT OR Apache-2.0 | crates.io |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | crates.io |
| image | 0.25.10 | MIT OR Apache-2.0 | crates.io |
| indexmap | 1.9.3 | Apache-2.0 OR MIT | crates.io |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | crates.io |
| inout | 0.1.4 | MIT OR Apache-2.0 | crates.io |
| integer-encoding | 3.0.4 | MIT | crates.io |
| inventory | 0.3.24 | MIT OR Apache-2.0 | crates.io |
| iotadb-bm25 | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/iotadb @ deb7b7ad |
| ipnet | 2.12.2 | MIT OR Apache-2.0 | crates.io |
| is_terminal_polyfill | 1.70.2 | MIT OR Apache-2.0 | crates.io |
| itertools | 0.13.0 | MIT OR Apache-2.0 | crates.io |
| itoa | 1.0.18 | MIT OR Apache-2.0 | crates.io |
| jiff | 0.2.37 | Unlicense OR MIT | crates.io |
| jiff-core | 0.1.1 | Unlicense OR MIT | crates.io |
| jiff-static | 0.2.37 | Unlicense OR MIT | crates.io |
| jiff-tzdb | 0.1.8 | Unlicense OR MIT | crates.io |
| jiff-tzdb-platform | 0.1.3 | Unlicense OR MIT | crates.io |
| jobserver | 0.1.35 | MIT OR Apache-2.0 | crates.io |
| js-sys | 0.3.106 | MIT OR Apache-2.0 | crates.io |
| keyring | 3.6.3 | MIT OR Apache-2.0 | crates.io |
| kleis | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/iotadb @ deb7b7ad |
| landlock | 0.4.7 | MIT OR Apache-2.0 | crates.io |
| lexical-core | 1.0.6 | MIT/Apache-2.0 | crates.io |
| lexical-parse-float | 1.0.6 | MIT/Apache-2.0 | crates.io |
| lexical-parse-integer | 1.0.6 | MIT/Apache-2.0 | crates.io |
| lexical-util | 1.0.7 | MIT/Apache-2.0 | crates.io |
| lexical-write-float | 1.0.6 | MIT/Apache-2.0 | crates.io |
| lexical-write-integer | 1.0.6 | MIT/Apache-2.0 | crates.io |
| libc | 0.2.189 | MIT OR Apache-2.0 | crates.io |
| libdbus-sys | 0.2.7 | Apache-2.0/MIT | crates.io |
| libm | 0.2.16 | MIT | crates.io |
| libsqlite3-sys | 0.39.1 | MIT | crates.io |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | crates.io |
| litemap | 0.8.3 | Unicode-3.0 | crates.io |
| litrs | 1.1.0 | MIT OR Apache-2.0 | crates.io |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | crates.io |
| log | 0.4.34 | MIT OR Apache-2.0 | crates.io |
| lz4_flex | 0.13.2 | MIT | crates.io |
| memchr | 2.8.3 | Unlicense OR MIT | crates.io |
| memmap2 | 0.9.11 | MIT OR Apache-2.0 | crates.io |
| memoffset | 0.9.1 | MIT | crates.io |
| mime | 0.3.17 | MIT OR Apache-2.0 | crates.io |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | crates.io |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | crates.io |
| mio | 1.2.3 | MIT | crates.io |
| moka | 0.12.16 | (MIT OR Apache-2.0) AND Apache-2.0 | crates.io |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 | crates.io |
| multiversion_no_op | 1.0.0 | Apache-2.0 OR MIT | crates.io |
| murmur3 | 0.5.2 | MIT/Apache-2.0 | crates.io |
| native-tls | 0.2.18 | MIT OR Apache-2.0 | crates.io |
| nix | 0.29.0 | MIT | crates.io |
| nix | 0.31.3 | MIT | crates.io |
| num | 0.4.3 | MIT OR Apache-2.0 | crates.io |
| num-bigint | 0.4.8 | MIT OR Apache-2.0 | crates.io |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | crates.io |
| num-conv | 0.2.2 | MIT OR Apache-2.0 | crates.io |
| num-integer | 0.1.47 | MIT OR Apache-2.0 | crates.io |
| num-iter | 0.1.46 | MIT OR Apache-2.0 | crates.io |
| num-rational | 0.4.2 | MIT OR Apache-2.0 | crates.io |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | crates.io |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | crates.io |
| once_cell_polyfill | 1.70.2 | MIT OR Apache-2.0 | crates.io |
| opaque-debug | 0.3.1 | MIT OR Apache-2.0 | crates.io |
| openssl | 0.10.82 | Apache-2.0 | crates.io |
| openssl-macros | 0.1.1 | MIT/Apache-2.0 | crates.io |
| openssl-probe | 0.2.1 | MIT OR Apache-2.0 | crates.io |
| openssl-sys | 0.9.118 | MIT | crates.io |
| ordered-float | 3.9.2 | MIT | crates.io |
| ordered-float | 4.6.0 | MIT | crates.io |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 | crates.io |
| parking | 2.2.1 | Apache-2.0 OR MIT | crates.io |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | crates.io |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | crates.io |
| parquet | 58.4.2 | Apache-2.0 | crates.io |
| paste | 1.0.15 | MIT OR Apache-2.0 | crates.io |
| pbkdf2 | 0.12.2 | MIT OR Apache-2.0 | crates.io |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | crates.io |
| pin-project-lite | 0.2.17 | Apache-2.0 OR MIT | crates.io |
| piper | 0.2.5 | MIT OR Apache-2.0 | crates.io |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | crates.io |
| png | 0.18.1 | MIT OR Apache-2.0 | crates.io |
| polling | 3.11.0 | Apache-2.0 OR MIT | crates.io |
| polyval | 0.6.2 | Apache-2.0 OR MIT | crates.io |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT | crates.io |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT | crates.io |
| potential_utf | 0.1.6 | Unicode-3.0 | crates.io |
| powerfmt | 0.2.0 | MIT OR Apache-2.0 | crates.io |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 | crates.io |
| prettyplease | 0.3.0 | MIT OR Apache-2.0 | crates.io |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | crates.io |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | crates.io |
| psl | 2.1.282 | MIT/Apache-2.0 | crates.io |
| psl-types | 2.0.11 | MIT/Apache-2.0 | crates.io |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 | crates.io |
| quad-rand | 0.2.3 | MIT | crates.io |
| quick-xml | 0.42.0 | MIT | crates.io |
| quote | 1.0.47 | MIT OR Apache-2.0 | crates.io |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | crates.io |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | crates.io |
| rand | 0.8.8 | MIT OR Apache-2.0 | crates.io |
| rand | 0.9.5 | MIT OR Apache-2.0 | crates.io |
| rand_chacha | 0.3.1 | MIT OR Apache-2.0 | crates.io |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 | crates.io |
| rand_core | 0.6.4 | MIT OR Apache-2.0 | crates.io |
| rand_core | 0.9.5 | MIT OR Apache-2.0 | crates.io |
| redox_syscall | 0.5.18 | MIT | crates.io |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 | crates.io |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 | crates.io |
| regex | 1.13.1 | MIT OR Apache-2.0 | crates.io |
| regex-automata | 0.4.18 | MIT OR Apache-2.0 | crates.io |
| regex-lite | 0.1.9 | MIT OR Apache-2.0 | crates.io |
| regex-syntax | 0.8.11 | MIT OR Apache-2.0 | crates.io |
| reqwest | 0.12.28 | MIT OR Apache-2.0 | crates.io |
| ring | 0.17.14 | Apache-2.0 AND ISC | crates.io |
| roaring | 0.11.5 | MIT OR Apache-2.0 | crates.io |
| rsqlite-vfs | 0.2.0 | MIT | crates.io |
| ruler | 0.1.0 | MIT OR Apache-2.0 | git https://github.com/webfold-ai/ruler @ 6994c742 |
| rusqlite | 0.41.1 | MIT | crates.io |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 | crates.io |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | crates.io |
| rustls | 0.23.46 | Apache-2.0 OR ISC OR MIT | crates.io |
| rustls-native-certs | 0.8.4 | Apache-2.0 OR ISC OR MIT | crates.io |
| rustls-pki-types | 1.15.1 | MIT OR Apache-2.0 | crates.io |
| rustls-webpki | 0.103.16 | ISC | crates.io |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | crates.io |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 | crates.io |
| same-file | 1.0.6 | Unlicense/MIT | crates.io |
| schannel | 0.1.29 | MIT | crates.io |
| schemars | 0.9.0 | MIT | crates.io |
| schemars | 1.2.2 | MIT | crates.io |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | crates.io |
| secret-service | 4.0.0 | MIT OR Apache-2.0 | crates.io |
| security-framework | 2.11.1 | MIT OR Apache-2.0 | crates.io |
| security-framework | 3.7.0 | MIT OR Apache-2.0 | crates.io |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 | crates.io |
| semver | 1.0.28 | MIT OR Apache-2.0 | crates.io |
| seq-macro | 0.3.6 | MIT OR Apache-2.0 | crates.io |
| serde | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde-big-array | 0.5.1 | MIT OR Apache-2.0 | crates.io |
| serde_bytes | 0.11.19 | MIT OR Apache-2.0 | crates.io |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde_json | 1.0.151 | MIT OR Apache-2.0 | crates.io |
| serde_norway | 0.9.42 | MIT OR Apache-2.0 | crates.io |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 | crates.io |
| serde_spanned | 0.6.9 | MIT OR Apache-2.0 | crates.io |
| serde_urlencoded | 0.7.1 | MIT/Apache-2.0 | crates.io |
| serde_with | 3.24.0 | MIT OR Apache-2.0 | crates.io |
| serde_with_macros | 3.24.0 | MIT OR Apache-2.0 | crates.io |
| sha1 | 0.10.7 | MIT OR Apache-2.0 | crates.io |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | crates.io |
| shlex | 2.0.1 | MIT OR Apache-2.0 | crates.io |
| signal-hook-registry | 1.4.8 | MIT OR Apache-2.0 | crates.io |
| simd-adler32 | 0.3.10 | MIT | crates.io |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | crates.io |
| similar | 2.7.0 | Apache-2.0 | crates.io |
| slab | 0.4.12 | MIT | crates.io |
| smallvec | 1.16.2 | MIT OR Apache-2.0 | crates.io |
| snap | 1.1.2 | BSD-3-Clause | crates.io |
| socket2 | 0.6.5 | MIT OR Apache-2.0 | crates.io |
| sqlite-wasm-rs | 0.6.3 | MIT | crates.io |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | crates.io |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | crates.io |
| strsim | 0.11.1 | MIT | crates.io |
| strum | 0.27.2 | MIT | crates.io |
| strum_macros | 0.27.2 | MIT | crates.io |
| subtle | 2.6.1 | BSD-3-Clause | crates.io |
| superdocuments | 0.9.1 | Apache-2.0 | git https://github.com/webfold-ai/superdocuments @ ea1dbe57 |
| syn | 2.0.119 | MIT OR Apache-2.0 | crates.io |
| syn | 3.0.6 | MIT OR Apache-2.0 | crates.io |
| sync_wrapper | 1.0.2 | Apache-2.0 | crates.io |
| synstructure | 0.14.0 | MIT | crates.io |
| system-configuration | 0.7.0 | MIT OR Apache-2.0 | crates.io |
| system-configuration-sys | 0.6.0 | MIT OR Apache-2.0 | crates.io |
| tagptr | 0.2.0 | MIT/Apache-2.0 | crates.io |
| tar | 0.4.46 | MIT OR Apache-2.0 | crates.io |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | crates.io |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | crates.io |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | crates.io |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | crates.io |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | crates.io |
| thrift | 0.23.0 | Apache-2.0 | crates.io |
| time | 0.3.55 | MIT OR Apache-2.0 | crates.io |
| time-core | 0.1.9 | MIT OR Apache-2.0 | crates.io |
| time-macros | 0.2.32 | MIT OR Apache-2.0 | crates.io |
| tiny-keccak | 2.0.2 | CC0-1.0 | crates.io |
| tinystr | 0.8.4 | Unicode-3.0 | crates.io |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | crates.io |
| tokio | 1.54.1 | MIT | crates.io |
| tokio-macros | 2.7.2 | MIT | crates.io |
| tokio-native-tls | 0.3.1 | MIT | crates.io |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 | crates.io |
| tokio-tungstenite | 0.24.0 | MIT | crates.io |
| tokio-util | 0.7.20 | MIT | crates.io |
| toml | 0.8.23 | MIT OR Apache-2.0 | crates.io |
| toml_datetime | 0.6.11 | MIT OR Apache-2.0 | crates.io |
| toml_datetime | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| toml_edit | 0.22.27 | MIT OR Apache-2.0 | crates.io |
| toml_edit | 0.25.17+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| toml_parser | 1.1.5+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| toml_write | 0.1.2 | MIT OR Apache-2.0 | crates.io |
| tower | 0.5.3 | MIT | crates.io |
| tower-http | 0.6.11 | MIT | crates.io |
| tower-layer | 0.3.3 | MIT | crates.io |
| tower-service | 0.3.3 | MIT | crates.io |
| tracing | 0.1.44 | MIT | crates.io |
| tracing-attributes | 0.1.31 | MIT | crates.io |
| tracing-core | 0.1.36 | MIT | crates.io |
| transcode | 0.2.0 | MIT | git https://github.com/webfold-ai/transcode @ 8e65c5af |
| transport | 0.4.0 | Apache-2.0 | git https://github.com/webfold-ai/transport @ da83e13b |
| try-lock | 0.2.5 | MIT | crates.io |
| tungstenite | 0.24.0 | MIT OR Apache-2.0 | crates.io |
| twox-hash | 2.1.4 | MIT | crates.io |
| typed-builder | 0.20.1 | MIT OR Apache-2.0 | crates.io |
| typed-builder-macro | 0.20.1 | MIT OR Apache-2.0 | crates.io |
| typed-path | 0.12.3 | MIT OR Apache-2.0 | crates.io |
| typeid | 1.0.3 | MIT OR Apache-2.0 | crates.io |
| typenum | 1.20.1 | MIT OR Apache-2.0 | crates.io |
| typetag | 0.2.23 | MIT OR Apache-2.0 | crates.io |
| typetag-impl | 0.2.23 | MIT OR Apache-2.0 | crates.io |
| uds_windows | 1.2.1 | MIT | crates.io |
| unicode-bidi | 0.3.18 | MIT OR Apache-2.0 | crates.io |
| unicode-ident | 1.0.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | crates.io |
| unicode-linebreak | 0.1.5 | Apache-2.0 | crates.io |
| unicode-width | 0.2.2 | MIT OR Apache-2.0 | crates.io |
| universal-hash | 0.5.1 | MIT OR Apache-2.0 | crates.io |
| unsafe-libyaml-norway | 0.2.15 | MIT | crates.io |
| untrusted | 0.7.1 | ISC | crates.io |
| untrusted | 0.9.0 | ISC | crates.io |
| ureq | 2.12.1 | MIT OR Apache-2.0 | crates.io |
| url | 2.5.8 | MIT OR Apache-2.0 | crates.io |
| utf-8 | 0.7.6 | MIT OR Apache-2.0 | crates.io |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT | crates.io |
| utf8parse | 0.2.2 | Apache-2.0 OR MIT | crates.io |
| uuid | 1.26.1 | Apache-2.0 OR MIT | crates.io |
| vcpkg | 0.2.15 | MIT/Apache-2.0 | crates.io |
| version_check | 0.9.5 | MIT/Apache-2.0 | crates.io |
| walkdir | 2.5.0 | Unlicense/MIT | crates.io |
| want | 0.3.1 | MIT | crates.io |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | crates.io |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | crates.io |
| wasm-bindgen | 0.2.129 | MIT OR Apache-2.0 | crates.io |
| wasm-bindgen-futures | 0.4.79 | MIT OR Apache-2.0 | crates.io |
| wasm-bindgen-macro | 0.2.129 | MIT OR Apache-2.0 | crates.io |
| wasm-bindgen-macro-support | 0.2.129 | MIT OR Apache-2.0 | crates.io |
| wasm-bindgen-shared | 0.2.129 | MIT OR Apache-2.0 | crates.io |
| web-sys | 0.3.106 | MIT OR Apache-2.0 | crates.io |
| webpki-roots | 0.26.11 | CDLA-Permissive-2.0 | crates.io |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 | crates.io |
| winapi-util | 0.1.11 | Unlicense OR MIT | crates.io |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | crates.io |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | crates.io |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | crates.io |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | crates.io |
| windows-registry | 0.6.1 | MIT OR Apache-2.0 | crates.io |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | crates.io |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | crates.io |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | crates.io |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | crates.io |
| windows-sys | 0.60.2 | MIT OR Apache-2.0 | crates.io |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | crates.io |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows-targets | 0.53.5 | MIT OR Apache-2.0 | crates.io |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_aarch64_gnullvm | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_aarch64_msvc | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_i686_gnu | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_i686_gnullvm | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_i686_msvc | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_x86_64_gnu | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_x86_64_gnullvm | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | crates.io |
| windows_x86_64_msvc | 0.53.1 | MIT OR Apache-2.0 | crates.io |
| winnow | 0.7.15 | MIT | crates.io |
| winnow | 1.0.4 | MIT | crates.io |
| wirefold | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/wirefold @ 28d87579 |
| wirefold | 0.1.0 | Apache-2.0 | git https://github.com/webfold-ai/wirefold @ 98df8bfb |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | crates.io |
| writeable | 0.6.4 | Unicode-3.0 | crates.io |
| xattr | 1.6.1 | MIT OR Apache-2.0 | crates.io |
| xdg-home | 1.3.0 | MIT | crates.io |
| yoke | 0.8.3 | Unicode-3.0 | crates.io |
| yoke-derive | 0.8.4 | Unicode-3.0 | crates.io |
| zbus | 4.4.0 | MIT | crates.io |
| zbus_macros | 4.4.0 | MIT | crates.io |
| zbus_names | 3.0.0 | MIT | crates.io |
| zerocopy | 0.8.59 | BSD-2-Clause OR Apache-2.0 OR MIT | crates.io |
| zerocopy-derive | 0.8.59 | BSD-2-Clause OR Apache-2.0 OR MIT | crates.io |
| zerofrom | 0.1.8 | Unicode-3.0 | crates.io |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | crates.io |
| zeroize | 1.9.0 | Apache-2.0 OR MIT | crates.io |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT | crates.io |
| zerotrie | 0.2.5 | Unicode-3.0 | crates.io |
| zerovec | 0.11.8 | Unicode-3.0 | crates.io |
| zerovec-derive | 0.11.6 | Unicode-3.0 | crates.io |
| zip | 9.0.5 | MIT | crates.io |
| zlib-rs | 0.6.8 | Zlib | crates.io |
| zmij | 1.0.23 | MIT | crates.io |
| zopfli | 0.8.3 | Apache-2.0 | crates.io |
| zstd | 0.13.4 | BSD-3-Clause | crates.io |
| zstd-safe | 7.4.0 | BSD-3-Clause | crates.io |
| zstd-sys | 2.1.2+zstd.1.5.7 | BSD-3-Clause | crates.io |
| zune-core | 0.5.3 | MIT OR Apache-2.0 OR Zlib | crates.io |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | crates.io |
| zvariant | 4.2.0 | MIT | crates.io |
| zvariant_derive | 4.2.0 | MIT | crates.io |
| zvariant_utils | 2.1.0 | MIT | crates.io |
