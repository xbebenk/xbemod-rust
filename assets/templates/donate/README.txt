Folder template Donate & Request CC (resolusi MuMu 1080x760)
==============================================================
1. buttons/
   - donate_btn.png           : Tombol hijau "Donate" di clan chat (wajib untuk donate)
   - donate_window_anchor.png : Anchor di popup DonateWindow, misal pojok kiri-atas / header "Donate"
                                (wajib untuk donate — dipakai mencari posisi Y popup yang dinamis)
   - request_btn.png          : Tombol "Request" aktif di clan chat (wajib untuk request)
   - request_made.png         : (Opsional) Tombol cooldown/sudah request
   - send_request_btn.png     : Tombol "Send" hijau di popup Request (wajib untuk request)
   - i_understand.png         : (Opsional) Tombol "I Understand" aturan chat pertama kali
   - scroll_up.png            : (Opsional) Tombol panah hijau scroll ke atas di chat
   - scroll_down.png          : (Opsional) Tombol panah hijau scroll ke bawah di chat

2. troops/  (nama file sesuai list "Donate Troops" di GUI, misal Balloon.png atau Balloon_2.png)
3. spells/  (nama file sesuai list "Donate Spells" di GUI, misal Rage.png, Freeze.png)
4. sieges/  (nama file sesuai list "Donate Sieges" di GUI, misal StoneSlammer.png)

Catatan Kalibrasi di crates/xbemod-core/src/screen.rs (bagian Default CoCScreenConfig):
- chat_new_badge           : 2 titik pixel merah badge notifikasi di tab chat pada MainScreen
- donate_troop_offset_rect : (dx, dy, w, h) relatif dari top-left (wx, wy) donate_window_anchor.png
- donate_spell_offset_rect : (dx, dy, w, h) relatif dari top-left (wx, wy) donate_window_anchor.png
- Menutup DonateWindow otomatis klik ulang tombol Donate (bx, by) yang membuka popup tersebut.