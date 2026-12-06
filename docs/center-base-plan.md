# Plan: Inisialisasi Git (commit pertama) + rapikan .gitignore

## Goal
Repo sudah `git init` (branch `main`, 0 commit). Rapikan `.gitignore`, pindahkan plan ke `docs/`,
lalu buat commit pertama yang bersih (tanpa artefak build/log dan tanpa `.kilo/`).

## Konteks
- `git rev-parse --is-inside-work-tree` = true; `git log` = belum ada commit.
- Untracked saat ini: `.gitignore`, `.kilo/`, `Cargo.toml`, `Logs/`, `assets/`, `crates/`,
  `plan.md`, `tools/`, `xtask/`, `rust-toolchain.toml`, dan artefak: `build_final.txt`,
  `build_release.txt`, `build_release_final.txt`, `run1_out.txt`.
- `.gitignore` saat ini sudah mengabaikan `/target`, `Cargo.lock`, `*.pdb`, `*.log`, `Profiles/`,
  `assets/ocr_symbols/**/*.imglocdat`.
- `.kilo/` punya `.gitignore` sendiri (mengabaikan dirinya + node stuff), tetapi `plans/` tidak.

## Keputusan
- Plan dipindah ke `docs/` (tracked). Sumber artefak (`.kilo/`, `Logs/`, `build_*.txt`,
  `run1_out.txt`) **diabaikan**.
- Commit pertama pesan: `Initial commit`.

## Langkah (urut)
1. **Buat `docs/` dan pindahkan plan**:
   - `mkdir docs` (bila belum ada).
   - `mv .kilo/plans/1796526258418-center-base-plan.md docs/center-base-plan.md`
     (pindahkan file plan; `docs/` jadi tracked).
2. **Update `.gitignore` (root)** — tambahkan baris:
   ```
   /Logs
   build_*.txt
   run1_out.txt
   .kilo/
   ```
   (pertahankan baris lama; `Cargo.lock` tetap diabaikan).
3. **Stage**: `git add -A` (artefak & `.kilo/` otomatis terabaikan).
4. **Commit**: `git commit -m "Initial commit"`.
5. **Verifikasi**: `git status` (bersih, `.kilo/`/`Logs/` tidak muncul), `git log --oneline -1`,
   `git ls-files docs/` (plan ada).

## Failure Modes
- `.kilo/` belum masuk `.gitignore` sebelum `add` → plan lama ikut tracked; pastikan langkah 2 sebelum 3.
- `Cargo.lock` diabaikan (library) — bila ingin binary reproducible, hapus dari ignore (di luar scope).
- Commit tanpa identitas git → set `user.name`/`user.email` bila belum (di luar scope, minta user).
- Artefak lain (mis. `*.imglocdat`) sudah diabaikan; cek `git status` sebelum commit.

## Validasi
- `git status --short` tidak menampilkan `Logs/`, `build_*.txt`, `run1_out.txt`, `.kilo/`.
- `git log --oneline -1` = `Initial commit`.
- `docs/center-base-plan.md` tracked (`git ls-files docs/`).

## Catatan
- Perintah `git init`/`git add`/`git commit`/`mv`/`mkdir` bersifat mutating → minta user switch ke agent implementasi.
- Jangan commit secret; `Profiles/` sudah diabaikan.