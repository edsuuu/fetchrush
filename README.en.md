# Fetchrush

A download manager written in Rust: it fetches a file in several segments at once and resumes what was interrupted. Desktop window, command line and an extension for Chromium browsers. The interface is in Brazilian Portuguese. [Português](README.md)

## Try it

Requires Rust 1.97.1 or newer. Used on macOS (Apple Silicon). On Windows and Linux the test suite passes in CI, but nobody has opened the window there yet.

```sh
git clone https://github.com/edsuuu/fetchrush && cd fetchrush
cargo run --release -p fetchrush-faults -- --size 64 --rate 1024   # sample server on 127.0.0.1:4759
cargo run --release -p fetchrush-cli -- download http://127.0.0.1:4759/example.bin -o downloads
```

Stop it with Ctrl-C and run the same command again: it resumes. With the window (`cargo run --release -p fetchrush-app`) or `fetchrush serve` already open, use `add` instead of `download`.

Without `-o`, `download` saves to the current folder and `add` to the system downloads folder, in a subfolder per category.

## Known limits

No cookies or site login, HTTP/1.1 only, no video capture or DRM circumvention, one `fetchrush download` per data folder. Full list, in Portuguese, under [Limites conhecidos](README.md#limites-conhecidos).

## License

[Apache-2.0](LICENSE). Bundled fonts and icons keep their own licenses, see [NOTICE](NOTICE).
