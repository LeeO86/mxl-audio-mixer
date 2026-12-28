# Third-party software in the image

Written by `docker/licenses.sh` during the image build. The source code of the mixer is MIT (`LICENSE`).
The image label also names the licences of what is linked into the mixer (MPL-2.0 is Eigen in ONNX Runtime)
or added beside it. The Ubuntu base image has its own licences, among them the GPL for separate programs such
as bash; the last table lists them. The mixer is not linked with a GPL library. In the image
this file is `/usr/share/doc/mxl-audio-mixer/THIRD_PARTY_LICENSES.md`; the texts are in `licenses/` beside it.

## libmxl

| Name | Version | Licence | Source | Texts |
| --- | --- | --- | --- | --- |
| MXL (shared library, and the Rust bindings in the binaries) | 218ddaa0a08c12ffe75fc475ae65aa3d9eef16d7 | Apache-2.0 | https://github.com/dmf-mxl/mxl | `licenses/mxl` |
| fmt (in libmxl) | 12.2.1 | MIT | https://github.com/fmtlib/fmt | `licenses/fmt` |
| spdlog (in libmxl) | 1.17.0#1 | MIT | https://github.com/gabime/spdlog | `licenses/spdlog` |
| stduuid (in libmxl) | 1.2.3 | MIT | https://github.com/mariusbancila/stduuid | `licenses/stduuid` |
| Microsoft GSL (in libmxl) | 4.2.2 | MIT | https://github.com/microsoft/GSL | `licenses/ms-gsl` |
| libuuid (in libmxl) | 1.0.3#17 | BSD-3-Clause | https://sourceforge.net/projects/libuuid/ | `licenses/libuuid` |
| picojson (in libmxl) | 1.3.0#3 | BSD-2-Clause | https://github.com/kazuho/picojson | `licenses/picojson` |

## In the binaries

| Name | Version | Licence | Source | Texts |
| --- | --- | --- | --- | --- |
| libopus (built by opusic-sys) | as in opusic-sys | BSD-3-Clause | https://opus-codec.org | `licenses/opus` |
| ONNX Runtime (prebuilt, linked by ort; its own parts are in its notices) | 1.31.0 | MIT | https://github.com/microsoft/onnxruntime | `licenses/onnxruntime` |
| Silero VAD (model) | file sha256 1a153a22f450 | MIT | https://github.com/snakers4/silero-vad | `licenses/silero-vad` |
| Com-IS-Assist (control core, ported) | 5bdd96b | MIT | Andreas Weiss | `licenses/com-is-assist` |
| Rust standard library | 1.97.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/rust | `licenses/rust-std` |

## Rust crates

| Name | Version | Licence | Source | Texts |
| --- | --- | --- | --- | --- |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/atomic-waker | `licenses/crate-atomic-waker-1.1.2` |
| aws-lc-rs | 1.18.1 | ISC AND (Apache-2.0 OR ISC) | https://github.com/aws/aws-lc-rs | `licenses/crate-aws-lc-rs-1.18.1` |
| aws-lc-sys | 0.45.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | https://github.com/aws/aws-lc-rs | `licenses/crate-aws-lc-sys-0.45.0` |
| axum-core | 0.5.6 | MIT | https://github.com/tokio-rs/axum | `licenses/crate-axum-core-0.5.6` |
| axum | 0.8.9 | MIT | https://github.com/tokio-rs/axum | `licenses/crate-axum-0.8.9` |
| base64 | 0.22.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 | `licenses/crate-base64-0.22.1` |
| base64 | 0.23.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 | `licenses/crate-base64-0.23.1` |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags | `licenses/crate-bitflags-2.13.2` |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | `licenses/crate-block-buffer-0.10.4` |
| bytes | 1.12.1 | MIT | https://github.com/tokio-rs/bytes | `licenses/crate-bytes-1.12.1` |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | `licenses/crate-cfg-if-1.0.5` |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | `licenses/crate-cpufeatures-0.2.17` |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | `licenses/crate-crypto-common-0.1.7` |
| data-encoding | 2.11.1 | MIT | https://github.com/ia0/data-encoding | `licenses/crate-data-encoding-2.11.1` |
| digest | 0.10.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | `licenses/crate-digest-0.10.7` |
| errno | 0.3.14 | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno | `licenses/crate-errno-0.3.14` |
| form_urlencoded | 1.2.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url | `licenses/crate-form_urlencoded-1.2.2` |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-channel-0.3.34` |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-core-0.3.34` |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-executor-0.3.34` |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-io-0.3.34` |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-sink-0.3.34` |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-task-0.3.34` |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-util-0.3.34` |
| futures | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | `licenses/crate-futures-0.3.34` |
| generic-array | 0.14.7 | MIT | https://github.com/fizyk20/generic-array.git | `licenses/crate-generic-array-0.14.7` |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | `licenses/crate-getrandom-0.3.4` |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | `licenses/crate-getrandom-0.4.3` |
| hostname | 0.4.2 | MIT | https://github.com/djc/hostname | `licenses/crate-hostname-0.4.2` |
| http-body-util | 0.1.5 | MIT | https://github.com/hyperium/http-body | `licenses/crate-http-body-util-0.1.5` |
| http-body | 1.1.0 | MIT | https://github.com/hyperium/http-body | `licenses/crate-http-body-1.1.0` |
| httparse | 1.10.1 | MIT OR Apache-2.0 | https://github.com/seanmonstar/httparse | `licenses/crate-httparse-1.10.1` |
| httpdate | 1.0.3 | MIT OR Apache-2.0 | https://github.com/pyfisch/httpdate | `licenses/crate-httpdate-1.0.3` |
| http | 1.5.0 | MIT OR Apache-2.0 | https://github.com/hyperium/http | `licenses/crate-http-1.5.0` |
| hyper-rustls | 0.27.10 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/hyper-rustls | `licenses/crate-hyper-rustls-0.27.10` |
| hyper-util | 0.1.21 | MIT | https://github.com/hyperium/hyper-util | `licenses/crate-hyper-util-0.1.21` |
| hyper | 1.12.0 | MIT | https://github.com/hyperium/hyper | `licenses/crate-hyper-1.12.0` |
| icu_collections | 2.3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_collections-2.3.0` |
| icu_locale_core | 2.3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_locale_core-2.3.0` |
| icu_normalizer_data | 2.3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_normalizer_data-2.3.0` |
| icu_normalizer | 2.3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_normalizer-2.3.0` |
| icu_properties_data | 2.3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_properties_data-2.3.0` |
| icu_properties | 2.3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_properties-2.3.0` |
| icu_provider | 2.3.1 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-icu_provider-2.3.1` |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | https://github.com/hsivonen/idna_adapter | `licenses/crate-idna_adapter-1.2.2` |
| idna | 1.1.0 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ | `licenses/crate-idna-1.1.0` |
| ipnet | 2.12.2 | MIT OR Apache-2.0 | https://github.com/krisprice/ipnet | `licenses/crate-ipnet-2.12.2` |
| itoa | 1.0.18 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa | `licenses/crate-itoa-1.0.18` |
| lazy_static | 1.5.1 | MIT OR Apache-2.0 | https://github.com/rust-lang-nursery/lazy-static.rs | `licenses/crate-lazy_static-1.5.1` |
| libc | 0.2.190 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc | `licenses/crate-libc-0.2.190` |
| libloading | 0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ | `licenses/crate-libloading-0.8.9` |
| litemap | 0.8.3 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-litemap-0.8.3` |
| log | 0.4.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/log | `licenses/crate-log-0.4.34` |
| matchers | 0.2.0 | MIT | https://github.com/hawkw/matchers | `licenses/crate-matchers-0.2.0` |
| matchit | 0.8.4 | MIT AND BSD-3-Clause | https://github.com/ibraheemdev/matchit | `licenses/crate-matchit-0.8.4` |
| memchr | 2.8.3 | Unlicense OR MIT | https://github.com/BurntSushi/memchr | `licenses/crate-memchr-2.8.3` |
| mime | 0.3.17 | MIT OR Apache-2.0 | https://github.com/hyperium/mime | `licenses/crate-mime-0.3.17` |
| mio | 1.2.4 | MIT | https://github.com/tokio-rs/mio | `licenses/crate-mio-1.2.4` |
| mxl-nmos | 0.1.2 | MIT OR Apache-2.0 | https://github.com/LeeO86/mxl-nmos | `licenses/crate-mxl-nmos-0.1.2` |
| network-interface | 2.0.5 | MIT OR Apache-2.0 | https://github.com/EstebanBorai/network-interface | `licenses/crate-network-interface-2.0.5` |
| nu-ansi-term | 0.50.3 | MIT | https://github.com/nushell/nu-ansi-term | `licenses/crate-nu-ansi-term-0.50.3` |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell | `licenses/crate-once_cell-1.21.4` |
| openssl-probe | 0.2.1 | MIT OR Apache-2.0 | https://github.com/rustls/openssl-probe | `licenses/crate-openssl-probe-0.2.1` |
| opusic-sys | 0.7.5 | BSD-3-Clause | https://github.com/DoumanAsh/opusic-sys | `licenses/crate-opusic-sys-0.7.5` |
| opus | 0.4.0 | MIT/Apache-2.0 | https://github.com/SpaceManiac/opus-rs | `licenses/crate-opus-0.4.0` |
| ort-sys | 2.0.0-rc.14 | MIT OR Apache-2.0 | https://github.com/pykeio/ort | `licenses/crate-ort-sys-2.0.0-rc.14` |
| ort | 2.0.0-rc.14 | MIT OR Apache-2.0 | https://github.com/pykeio/ort | `licenses/crate-ort-2.0.0-rc.14` |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ | `licenses/crate-percent-encoding-2.3.2` |
| pin-project-lite | 0.2.17 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite | `licenses/crate-pin-project-lite-0.2.17` |
| potential_utf | 0.1.6 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-potential_utf-0.1.6` |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 | https://github.com/cryptocorrosion/cryptocorrosion | `licenses/crate-ppv-lite86-0.2.21` |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 | https://github.com/rust-random/rand | `licenses/crate-rand_chacha-0.9.0` |
| rand_core | 0.9.5 | MIT OR Apache-2.0 | https://github.com/rust-random/rand | `licenses/crate-rand_core-0.9.5` |
| rand | 0.9.5 | MIT OR Apache-2.0 | https://github.com/rust-random/rand | `licenses/crate-rand-0.9.5` |
| regex-automata | 0.4.18 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex | `licenses/crate-regex-automata-0.4.18` |
| regex-syntax | 0.8.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex | `licenses/crate-regex-syntax-0.8.11` |
| reqwest | 0.13.5 | MIT OR Apache-2.0 | https://github.com/seanmonstar/reqwest | `licenses/crate-reqwest-0.13.5` |
| rtrb | 0.4.0 | MIT OR Apache-2.0 | https://github.com/mgeier/rtrb | `licenses/crate-rtrb-0.4.0` |
| rustls-native-certs | 0.8.4 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/rustls-native-certs | `licenses/crate-rustls-native-certs-0.8.4` |
| rustls-pki-types | 1.15.1 | MIT OR Apache-2.0 | https://github.com/rustls/pki-types | `licenses/crate-rustls-pki-types-1.15.1` |
| rustls-platform-verifier | 0.7.1 | MIT OR Apache-2.0 | https://github.com/rustls/rustls-platform-verifier | `licenses/crate-rustls-platform-verifier-0.7.1` |
| rustls-webpki | 0.103.15 | ISC | https://github.com/rustls/webpki | `licenses/crate-rustls-webpki-0.103.15` |
| rustls | 0.23.45 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/rustls | `licenses/crate-rustls-0.23.45` |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 | https://github.com/dtolnay/ryu | `licenses/crate-ryu-1.0.23` |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | `licenses/crate-serde_core-1.0.229` |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | https://github.com/serde-rs/json | `licenses/crate-serde_json-1.0.154` |
| serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 | https://github.com/dtolnay/path-to-error | `licenses/crate-serde_path_to_error-0.1.20` |
| serde_urlencoded | 0.7.1 | MIT/Apache-2.0 | https://github.com/nox/serde_urlencoded | `licenses/crate-serde_urlencoded-0.7.1` |
| serde | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | `licenses/crate-serde-1.0.229` |
| sha1_smol | 1.0.1 | BSD-3-Clause | https://github.com/mitsuhiko/sha1-smol | `licenses/crate-sha1_smol-1.0.1` |
| sha1 | 0.10.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | `licenses/crate-sha1-0.10.7` |
| sharded-slab | 0.1.7 | MIT | https://github.com/hawkw/sharded-slab | `licenses/crate-sharded-slab-0.1.7` |
| signal-hook-registry | 1.4.8 | MIT OR Apache-2.0 | https://github.com/vorner/signal-hook | `licenses/crate-signal-hook-registry-1.4.8` |
| slab | 0.4.12 | MIT | https://github.com/tokio-rs/slab | `licenses/crate-slab-0.4.12` |
| smallvec | 1.16.3 | MIT OR Apache-2.0 | https://github.com/servo/rust-smallvec | `licenses/crate-smallvec-1.16.3` |
| socket2 | 0.6.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/socket2 | `licenses/crate-socket2-0.6.5` |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait | `licenses/crate-stable_deref_trait-1.2.1` |
| subtle | 2.6.1 | BSD-3-Clause | https://github.com/dalek-cryptography/subtle | `licenses/crate-subtle-2.6.1` |
| sync_wrapper | 1.0.2 | Apache-2.0 | https://github.com/Actyx/sync_wrapper | `licenses/crate-sync_wrapper-1.0.2` |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | `licenses/crate-thiserror-2.0.21` |
| thread_local | 1.1.10 | MIT OR Apache-2.0 | https://github.com/Amanieu/thread_local-rs | `licenses/crate-thread_local-1.1.10` |
| tinystr | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-tinystr-0.8.4` |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 | https://github.com/rustls/tokio-rustls | `licenses/crate-tokio-rustls-0.26.6` |
| tokio-tungstenite | 0.29.0 | MIT | https://github.com/snapview/tokio-tungstenite | `licenses/crate-tokio-tungstenite-0.29.0` |
| tokio | 1.53.2 | MIT | https://github.com/tokio-rs/tokio | `licenses/crate-tokio-1.53.2` |
| tower-http | 0.6.11 | MIT | https://github.com/tower-rs/tower-http | `licenses/crate-tower-http-0.6.11` |
| tower-http | 0.7.1 | MIT | https://github.com/tower-rs/tower-http | `licenses/crate-tower-http-0.7.1` |
| tower-layer | 0.3.3 | MIT | https://github.com/tower-rs/tower | `licenses/crate-tower-layer-0.3.3` |
| tower-service | 0.3.3 | MIT | https://github.com/tower-rs/tower | `licenses/crate-tower-service-0.3.3` |
| tower | 0.5.3 | MIT | https://github.com/tower-rs/tower | `licenses/crate-tower-0.5.3` |
| tracing-core | 0.1.36 | MIT | https://github.com/tokio-rs/tracing | `licenses/crate-tracing-core-0.1.36` |
| tracing-log | 0.2.0 | MIT | https://github.com/tokio-rs/tracing | `licenses/crate-tracing-log-0.2.0` |
| tracing-serde | 0.2.0 | MIT | https://github.com/tokio-rs/tracing | `licenses/crate-tracing-serde-0.2.0` |
| tracing-subscriber | 0.3.23 | MIT | https://github.com/tokio-rs/tracing | `licenses/crate-tracing-subscriber-0.3.23` |
| tracing | 0.1.44 | MIT | https://github.com/tokio-rs/tracing | `licenses/crate-tracing-0.1.44` |
| try-lock | 0.2.5 | MIT | https://github.com/seanmonstar/try-lock | `licenses/crate-try-lock-0.2.5` |
| tungstenite | 0.29.0 | MIT OR Apache-2.0 | https://github.com/snapview/tungstenite-rs | `licenses/crate-tungstenite-0.29.0` |
| typenum | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum | `licenses/crate-typenum-1.20.1` |
| untrusted | 0.9.0 | ISC | https://github.com/briansmith/untrusted | `licenses/crate-untrusted-0.9.0` |
| url | 2.5.8 | MIT OR Apache-2.0 | https://github.com/servo/rust-url | `licenses/crate-url-2.5.8` |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf8_iter | `licenses/crate-utf8_iter-1.0.4` |
| uuid | 1.28.0 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid | `licenses/crate-uuid-1.28.0` |
| want | 0.3.2 | MIT | https://github.com/seanmonstar/want | `licenses/crate-want-0.3.2` |
| writeable | 0.6.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-writeable-0.6.4` |
| yoke | 0.8.3 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-yoke-0.8.3` |
| zerocopy | 0.8.62 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy | `licenses/crate-zerocopy-0.8.62` |
| zerofrom | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-zerofrom-0.1.8` |
| zeroize | 1.9.1 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | `licenses/crate-zeroize-1.9.1` |
| zerotrie | 0.2.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-zerotrie-0.2.5` |
| zerovec | 0.11.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x | `licenses/crate-zerovec-0.11.8` |
| zmij | 1.0.23 | MIT | https://github.com/dtolnay/zmij | `licenses/crate-zmij-1.0.23` |

## Web page (embedded in the binary)

| Name | Version | Licence | Source | Texts |
| --- | --- | --- | --- | --- |
| vue | 3.5.43 | MIT | https://github.com/vuejs/core | `licenses/npm-vue` |
| @vue/reactivity | 3.5.43 | MIT | https://github.com/vuejs/core | `licenses/npm-_vue_reactivity` |
| @vue/runtime-core | 3.5.43 | MIT | https://github.com/vuejs/core | `licenses/npm-_vue_runtime-core` |
| @vue/runtime-dom | 3.5.43 | MIT | https://github.com/vuejs/core | `licenses/npm-_vue_runtime-dom` |
| @vue/shared | 3.5.43 | MIT | https://github.com/vuejs/core | `licenses/npm-_vue_shared` |
| @vue-flow/core | 1.48.2 | MIT | https://github.com/bcakmakoglu/vue-flow | `licenses/npm-_vue-flow_core` |
| @vue-flow/controls | 1.1.3 | MIT | https://github.com/bcakmakoglu/vue-flow/packages/plugins/controls | `licenses/npm-_vue-flow_controls` |
| @vue-flow/minimap | 1.5.4 | MIT | https://github.com/bcakmakoglu/vue-flow/packages/plugins/minimap | `licenses/npm-_vue-flow_minimap` |
| @vueuse/core | 10.11.1 | MIT | https://github.com/vueuse/vueuse | `licenses/npm-_vueuse_core` |
| @vueuse/shared | 10.11.1 | MIT | https://github.com/vueuse/vueuse | `licenses/npm-_vueuse_shared` |
| d3-color | 3.1.0 | ISC | https://github.com/d3/d3-color | `licenses/npm-d3-color` |
| d3-dispatch | 3.0.1 | ISC | https://github.com/d3/d3-dispatch | `licenses/npm-d3-dispatch` |
| d3-drag | 3.0.0 | ISC | https://github.com/d3/d3-drag | `licenses/npm-d3-drag` |
| d3-ease | 3.0.1 | BSD-3-Clause | https://github.com/d3/d3-ease | `licenses/npm-d3-ease` |
| d3-interpolate | 3.0.1 | ISC | https://github.com/d3/d3-interpolate | `licenses/npm-d3-interpolate` |
| d3-selection | 3.0.0 | ISC | https://github.com/d3/d3-selection | `licenses/npm-d3-selection` |
| d3-timer | 3.0.1 | ISC | https://github.com/d3/d3-timer | `licenses/npm-d3-timer` |
| d3-transition | 3.0.1 | ISC | https://github.com/d3/d3-transition | `licenses/npm-d3-transition` |
| d3-zoom | 3.0.0 | ISC | https://github.com/d3/d3-zoom | `licenses/npm-d3-zoom` |

## MediaMTX (a separate program)

MediaMTX v1.20.1, MIT, https://github.com/bluenviron/mediamtx, text in `/usr/share/doc/mediamtx/LICENSE`. The Go modules in it are named in its `go.mod`.

## Ubuntu packages

The texts are in `/usr/share/doc/<package>/copyright`, the sources on https://packages.ubuntu.com.

| Package | Version | Source package | Licences named in its copyright file |
| --- | --- | --- | --- |
| apt | 2.8.4ubuntu0.1 | apt | BSD-3-clause; Expat; GPL-2; GPL-2+ |
| base-files | 13ubuntu10.5 | base-files | see the file |
| base-passwd | 3.6.3build1 | base-passwd | GPL-2; public-domain |
| bash | 5.2.21-2ubuntu4 | bash | BSD-4-clause-UC; BSD-4-clause-UC and MIT-like; GFDL-NIV-1.3; GPL-2+; GPL-3+; GPL-3+ with Bison exception; Latex2e; MIT-like; permissive |
| bsdutils | 1:2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| ca-certificates | 20261130ubuntu0.24.04.1 | ca-certificates | GPL-2+; MPL-2.0 |
| coreutils | 9.4-3ubuntu6.3 | coreutils | BSD-4-clause-UC; FSFULLR; GFDL-NIV-1.3; GPL-3+; GPL-3+ and BSD-4-clause-UC; GPL-3+ and ISC; ISC |
| dash | 0.5.12-6ubuntu5 | dash | BSD-3-Clause; BSD-3-clause; GPL-2+; public-domain |
| debconf | 1.5.86ubuntu1 | debconf | BSD-2-clause |
| debianutils | 5.17build1 | debianutils | GPL-2+; SMAIL-GPL; public-domain |
| diffutils | 1:3.10-1ubuntu0.1 | diffutils | FSFAP; FSFULLR; GFDL-NIV-1.3; GPL-2+; GPL-3+; GPL-3+ and FSFULLR; GPL-3+ with autoconf exception; GPL-3+ with texinfo exception; LGPL-2.0+; LGPL-2.1+; LGPL-3.0+; LGPL-3.0+ or GPL-2+; X11; public-domain |
| dpkg | 1.22.6ubuntu6.6 | dpkg | GPL-2+; public-domain-s-s-d |
| e2fsprogs | 1.47.0-2.4~exp1ubuntu4.1 | e2fsprogs | Apache-2; BSD-3-Clause; GPL or MIT-US-export; GPL-2; GPL-2+ with Texinfo exception; ISC; Kazlib; LGPL-2; Latex2e |
| findutils | 4.9.0-5build1 | findutils | BSD-3-clause; BSD-3-clause and/or GPL-3+; FSFAP; FSFULLR; GFDL-NIV-1.3+; GPL with automake exception; GPL-2+; GPL-2+ with Autoconf-data exception; GPL-3+; GPL-3+ with Autoconf-data exception; GPL-3+ with Bison-2.2 exception; ISC; ISC and/or LGPL-2.1+; LGPL-2+; LGPL-2.1+; LGPL-3; LGPL-3+; X11; public-domain |
| gcc-14-base | 14.2.0-4ubuntu2~24.04.2 | gcc-14 | see the file |
| gpgv | 2.4.4-2ubuntu17.7 | gnupg2 | BSD-3-clause; CC0-1.0; Expat; GPL-2+; GPL-3+; GPL-3+ or BSD-3-clause; LGPL-2.1+; LGPL-3+; LGPL-3+ or GPL-2+; RFC-Reference; TinySCHEME; permissive |
| grep | 3.11-4build1 | grep | GPL-3+ |
| gzip | 1.12-1ubuntu3.2 | gzip | FSF-manpages; GFDL-1.3+-no-invariant; GPL-3+ |
| hostname | 3.23+nmu2ubuntu2 | hostname | GPL-2 |
| init-system-helpers | 1.66ubuntu1 | init-system-helpers | BSD-3-clause; GPL-2+ |
| libacl1 | 2.3.2-1build1.1 | acl | GPL-2+; LGPL-2+ |
| libapt-pkg6.0t64 | 2.8.4ubuntu0.1 | apt | BSD-3-clause; Expat; GPL-2; GPL-2+ |
| libassuan0 | 2.5.6-1build1 | libassuan | GAP; GAP~FSF; GPL-2+; GPL-2+ with libtool exception; GPL-3+; LGPL-2.1+; LGPL-3+ |
| libattr1 | 1:2.5.2-1ubuntu0.1 | attr | GPL-2+; LGPL-2+ |
| libaudit-common | 1:3.1.2-2.1ubuntu0.1 | audit | GPL-2; LGPL-2.1 |
| libaudit1 | 1:3.1.2-2.1ubuntu0.1 | audit | GPL-2; LGPL-2.1 |
| libblkid1 | 2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| libbz2-1.0 | 1.0.8-5.1ubuntu0.1 | bzip2 | BSD-variant; GPL-2 |
| libc-bin | 2.39-0ubuntu8.13 | glibc | see the file |
| libc6 | 2.39-0ubuntu8.13 | glibc | see the file |
| libcap-ng0 | 0.8.4-2build2 | libcap-ng | GPL-2+; GPL-3; LGPL-2.1+ |
| libcap2 | 1:2.66-5ubuntu2.4 | libcap2 | BSD-3-clause; BSD-3-clause or GPL-2; BSD-3-clause or GPL-2+; GPL-2; GPL-2+ |
| libcap2-bin | 1:2.66-5ubuntu2.4 | libcap2 | BSD-3-clause; BSD-3-clause or GPL-2; BSD-3-clause or GPL-2+; GPL-2; GPL-2+ |
| libcom-err2 | 1.47.0-2.4~exp1ubuntu4.1 | e2fsprogs | Apache-2; BSD-3-Clause; GPL or MIT-US-export; GPL-2; GPL-2+ with Texinfo exception; ISC; Kazlib; LGPL-2; Latex2e |
| libcrypt1 | 1:4.4.36-4build1 | libxcrypt | see the file |
| libdb5.3t64 | 5.3.28+dfsg2-7 | db5.3 | Artistic or BSD-3-clause; BSD-3-clause; BSD-3-clause-fjord; GPL; GPL or Artistic; GPL-3; MIT-old; Ms-PL; Sleepycat; Sleepycat and BSD-3-clause; TCL-like; X11; zlib |
| libdebconfclient0 | 0.271ubuntu3 | cdebconf | BSD-2-Clause; BSD-2-clause; GPL-2+ |
| libext2fs2t64 | 1.47.0-2.4~exp1ubuntu4.1 | e2fsprogs | Apache-2; BSD-3-Clause; GPL or MIT-US-export; GPL-2; GPL-2+ with Texinfo exception; ISC; Kazlib; LGPL-2; Latex2e |
| libffi8 | 3.4.6-1build1 | libffi | Expat; GPL; GPL-2+; GPL-3+; MPL-1.1 or GPL-2+ or LGPL-2.1+; X11; public-domain |
| libgcc-s1 | 14.2.0-4ubuntu2~24.04.2 | gcc-14 | see the file |
| libgcrypt20 | 1.10.3-2ubuntu0.2 | libgcrypt20 | see the file |
| libgmp10 | 2:6.3.0+dfsg-2ubuntu6.1 | gmp | GPL-2+; GPL-2+ or LGPL-3+; GPL-3+; GPL-3+ with Bison exception; LGPL-3+ |
| libgnutls30t64 | 3.8.3-1.1ubuntu3.6 | gnutls28 | Apache-2.0; BSD-3-Clause; CC0 license; Expat; GPLv3+; LGPLv2.1+; LGPLv3+_or_GPLv2+; The main library is licensed under GNU Lesser |
| libgpg-error0 | 1.47-3build2.1 | libgpg-error | BSD-3-clause; GPL-3+; LGPL-2.1+; LGPL-2.1+ or BSD-3-clause; g10-permissive |
| libhogweed6t64 | 3.9.1-2.2build1.1 | nettle | Expat; GAP; GPL-2; GPL-2+; GPL-3+ with Autoconf exception; LGPL-2+; LGPL-3+; LGPL-3+ or GPL-2+; public-domain |
| libidn2-0 | 2.3.7-2build1.1 | libidn2 | GPL-2+; GPL-3+; LGPL-3+; LGPL-3+ or GPL-2+; Unicode |
| liblz4-1 | 1.9.4-1build1.1 | lz4 | BSD-2-clause; GPL-2+; GPL-2+ or BSD-2-clause |
| liblzma5 | 5.6.1+really5.4.5-1ubuntu0.4 | xz-utils | Autoconf; GPL-2; GPL-2+; LGPL-2.1+; PD; PD-debian; config-h; noderivs; none; permissive-fsf; permissive-nowarranty; probably-PD |
| libmd0 | 1.1.0-2build1.1 | libmd | BSD-2-clause; BSD-2-clause-NetBSD; BSD-3-clause; BSD-3-clause-Aaron-D-Gifford; Beerware; ISC; public-domain-md4; public-domain-md5; public-domain-sha1 |
| libmount1 | 2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| libncursesw6 | 6.4+20240113-1ubuntu2.2 | ncurses | BSD-3-clause; MIT/X11; X11 |
| libnettle8t64 | 3.9.1-2.2build1.1 | nettle | Expat; GAP; GPL-2; GPL-2+; GPL-3+ with Autoconf exception; LGPL-2+; LGPL-3+; LGPL-3+ or GPL-2+; public-domain |
| libnpth0t64 | 1.6-3.1build1 | npth | LGPL-2.1+ |
| libp11-kit0 | 0.25.3-4ubuntu2.2 | p11-kit | Apache-2.0; BSD-3-clause; FSFAP; FSFULLR; GPL-2+ with Autoconf-data exception; GPL-3+ with Autoconf-data exception; ISC; LGPL-2.1+; X11; customFSFUL; customFSFULLRWD |
| libpam-modules | 1.5.3-5ubuntu5.7 | pam | BSD-3-clause or GPL; BSD-tcp_wrappers; Beerware; GPL-2; GPL-2+; GPL-3; GPL-3+ with Bison exception; LGPL-2+; public-domain |
| libpam-modules-bin | 1.5.3-5ubuntu5.7 | pam | BSD-3-clause or GPL; BSD-tcp_wrappers; Beerware; GPL-2; GPL-2+; GPL-3; GPL-3+ with Bison exception; LGPL-2+; public-domain |
| libpam-runtime | 1.5.3-5ubuntu5.7 | pam | BSD-3-clause or GPL; BSD-tcp_wrappers; Beerware; GPL-2; GPL-2+; GPL-3; GPL-3+ with Bison exception; LGPL-2+; public-domain |
| libpam0g | 1.5.3-5ubuntu5.7 | pam | BSD-3-clause or GPL; BSD-tcp_wrappers; Beerware; GPL-2; GPL-2+; GPL-3; GPL-3+ with Bison exception; LGPL-2+; public-domain |
| libpcre2-8-0 | 10.42-4ubuntu2.2 | pcre2 | BSD-2-clause; BSD-3-clause; BSD-3-clause-Cambridge with BINARY LIBRARY-LIKE PACKAGES exception; X11; public-domain |
| libproc2-0 | 2:4.0.4-4ubuntu3.3 | procps | GPL-2.0+; LGPL-2.0+; LGPL-2.1+ |
| libseccomp2 | 2.5.5-1ubuntu3.1 | libseccomp | LGPL-2.1 |
| libselinux1 | 3.5-2ubuntu2.1 | libselinux | GPL-2; public-domain |
| libsemanage-common | 3.5-1build5 | libsemanage | GPL-2; LGPL-2.1+ |
| libsemanage2 | 3.5-1build5 | libsemanage | GPL-2; LGPL-2.1+ |
| libsepol2 | 3.5-2build1 | libsepol | GPL-2; GPL-2+; LGPL-2.1+; Zlib |
| libsmartcols1 | 2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| libss2 | 1.47.0-2.4~exp1ubuntu4.1 | e2fsprogs | Apache-2; BSD-3-Clause; GPL or MIT-US-export; GPL-2; GPL-2+ with Texinfo exception; ISC; Kazlib; LGPL-2; Latex2e |
| libssl3t64 | 3.0.13-0ubuntu3.18 | openssl | Apache-2.0; Artistic; Artistic or GPL-1+; GPL-1+ |
| libstdc++6 | 14.2.0-4ubuntu2~24.04.2 | gcc-14 | see the file |
| libsystemd0 | 255.4-1ubuntu8.19 | systemd | CC0-1.0; Expat; GPL-2 with Linux-syscall-note exception; GPL-2+; LGPL-2.1+; public-domain |
| libtasn1-6 | 4.19.0-3ubuntu0.24.04.2 | libtasn1-6 | see the file |
| libtinfo6 | 6.4+20240113-1ubuntu2.2 | ncurses | BSD-3-clause; MIT/X11; X11 |
| libudev1 | 255.4-1ubuntu8.19 | systemd | CC0-1.0; Expat; GPL-2 with Linux-syscall-note exception; GPL-2+; LGPL-2.1+; public-domain |
| libunistring5 | 1.1-2build1.1 | libunistring | FreeSoftware; GFDL-NIV-1.2+; GPL-2+; GPL-2+ with distribution exception; GPL-2+ with distribution exception, Expat and GPL-2+; GPL-3+; GPL-3+ or GFDL-NIV-1.2+; LGPL-3+; LGPL-3+ or GPL-2+; X11 |
| libuuid1 | 2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| libxxhash0 | 0.8.2-2build1 | xxhash | BSD-2-clause; BSD-2-clause or GPL-2+; GPL-2+ |
| libzstd1 | 1.5.5+dfsg2-2ubuntu0.1 | libzstd | BSD-3-clause; BSD-3-clause or GPL-2; Expat; GPL-2; zlib |
| login | 1:4.13+dfsg1-4ubuntu3.2 | shadow | BSD-3-clause; GPL-1; GPL-2+; public-domain |
| logsave | 1.47.0-2.4~exp1ubuntu4.1 | e2fsprogs | Apache-2; BSD-3-Clause; GPL or MIT-US-export; GPL-2; GPL-2+ with Texinfo exception; ISC; Kazlib; LGPL-2; Latex2e |
| mawk | 1.3.4.20240123-1build1 | mawk | CC-BY-3.0; GPL-2.0-only; X11 |
| mount | 2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| ncurses-base | 6.4+20240113-1ubuntu2.2 | ncurses | BSD-3-clause; MIT/X11; X11 |
| ncurses-bin | 6.4+20240113-1ubuntu2.2 | ncurses | BSD-3-clause; MIT/X11; X11 |
| openssl | 3.0.13-0ubuntu3.18 | openssl | Apache-2.0; Artistic; Artistic or GPL-1+; GPL-1+ |
| passwd | 1:4.13+dfsg1-4ubuntu3.2 | shadow | BSD-3-clause; GPL-1; GPL-2+; public-domain |
| perl-base | 5.38.2-3.2ubuntu0.7 | perl | Artistic; Artistic or GPL-1+ or Artistic-dist; Artistic-2; Artistic-dist; BSD-3-clause; BSD-3-clause-GENERIC; BSD-3-clause-with-weird-numbering; BSD-4-clause-POWERDOG; BZIP; CC0-1.0; DONT-CHANGE-THE-GPL; Expat; Expat or GPL-1+ or Artistic; FSFAP; GPL-1+; GPL-1+ or Artistic; GPL-1+ or Artistic or Artistic-dist; GPL-1+ or Artistic, and BSD-3-clause-GENERIC; GPL-1+ or Artistic, and BSD-4-clause-POWERDOG; GPL-1+ or Artistic, and Expat; GPL-1+ or Artistic, and Unicode; GPL-2+; GPL-2+ or Artistic; GPL-3+-WITH-BISON-EXCEPTION; LGPL-2.1; REGCOMP; REGCOMP, and GPL-1+ or Artistic; SDBM-PUBLIC-DOMAIN; TEXT-TABS; Unicode; ZLIB |
| procps | 2:4.0.4-4ubuntu3.3 | procps | GPL-2.0+; LGPL-2.0+; LGPL-2.1+ |
| sed | 4.9-2ubuntu0.24.04.1 | sed | BSD-4-clause-UC; BSL-1; GFDL-NIV-1.3+; GPL-3+; GPL-3+ and ISC; ISC; X11; pcre |
| sensible-utils | 0.0.22 | sensible-utils | All-permissive; BSD-2-clause; GPL-2+; configure; installsh |
| sysvinit-utils | 3.08-6ubuntu3 | sysvinit | GPL-2.0; GPL-2.0+; GPL-3.0; LGPL-2.1+ |
| tar | 1.35+dfsg-3ubuntu0.5 | tar | GPL-2+; GPL-3+; GPL-3+ with Bison exception; LGPL-2.1+; LGPL-3+ |
| ubuntu-keyring | 2023.11.28.1 | ubuntu-keyring | see the file |
| unminimize | 0.2.1 | unminimize | GPL-2.0+ |
| util-linux | 2.39.3-9ubuntu6.7 | util-linux | BSD-3-clause; BSD-4-clause; BSLA; GPL-2; GPL-2+; GPL-3+; LGPL; LGPL-2+; LGPL-2.1+; LGPL-3+; MIT; public-domain |
| zlib1g | 1:1.3.dfsg-3.1ubuntu2.3 | zlib | Zlib |
