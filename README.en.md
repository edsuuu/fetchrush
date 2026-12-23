# Puxa

A download manager written in Rust: it fetches a file in several segments at once and resumes what was interrupted. Desktop window, command line and an extension for Chromium browsers. The interface is in Brazilian Portuguese. [Português](README.md)

## Try it

Requires Rust 1.97.1 or newer. Only tested on macOS (Apple Silicon); Windows passes `cargo check`, Linux is untested.

```sh
git clone https://github.com/edsuuu/puxa && cd puxa
cargo run --release -p puxa-falhas -- --tamanho 64 --taxa 1024   # sample server on 127.0.0.1:4269
cargo run --release -p puxa-cli -- baixar http://127.0.0.1:4269/exemplo.bin -o baixados
```

Stop it with Ctrl-C and run the same command again: it resumes. With the window (`cargo run --release -p puxa-app`) or `puxa servir` already open, use `adicionar` instead of `baixar`.

## Known limits

No cookies or site login, HTTP/1.1 only, no video capture or DRM circumvention, one `puxa baixar` per data folder. Full list, in Portuguese, under [Limites conhecidos](README.md#limites-conhecidos).

## License

[Apache-2.0](LICENSE). Bundled fonts and icons keep their own licenses, see [NOTICE](NOTICE).
