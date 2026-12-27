# Contributing

Thanks for helping. Small changes are the easiest to review.

## Fix or add a language

1. Edit `lang/xx.txt`, or copy `lang/en.txt` to a new file and translate the right side of each line. Keep `{}` and `||` as they are.
2. For a new language, add its line to `src/languages.in`.
3. Run `cargo test`. It checks that no text is missing.

## Add a file format

Readers are plain functions from bytes to text or pixels, so they are easy to test:

- `src/raster.rs`: pictures
- `src/office.rs`: documents, e-mail and books
- `src/data.rs`: data files
- `src/mesh.rs`: 3D models
- `src/font.rs`: fonts

Then connect the extension in `read`, in `src/preview.rs`. A damaged file must return `None`, never a wrong answer.

To try many real files at once, put them in a folder and run:

```
set SNIPEEK_SAMPLES=C:\path\to\files
cargo test samples -- --nocapture
```

Please do not commit sample files with personal data. Office writes the author's name inside them.

## Before you send it

```
cargo fmt
cargo test
```

Snipeek stays small on purpose. A new dependency needs a very good reason.
