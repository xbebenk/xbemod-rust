# Auto-Upgrade Assets TODO

Semua koordinat ROI memakai resolusi **1080x760** (MuMu Player 12). ROI di bawah adalah
placeholder awal (tunable) — sesuaikan setelah pengambilan screenshot nyata.

## menu/
| filename | deskripsi elemen UI | ROI 1080x760 (x,y,w,h) |
|---|---|---|
| `upgrade_icon.png` | Ikon "Upgrade" pada menu builder | 1040,50,40,40 |
| `builder_menu_frame.png` | Frame/menu builder (anchor layout) | 1000,40,80,720 |
| `upgrade_button.png` | Tombol "Upgrade" hijau di panel detail | 900,600,160,60 |
| `confirm_button.png` | Tombol konfirmasi (centang/hijau) | 540,620,120,50 |
| `cancel_button.png` | Tombol batal (silang/merah) | 420,620,120,50 |

## resources/
| filename | deskripsi elemen UI | ROI 1080x760 (x,y,w,h) |
|---|---|---|
| `res_gold.png` | Ikon sumber daya Gold | 20,10,32,32 |
| `res_elixir.png` | Ikon sumber daya Elixir | 60,10,32,32 |
| `res_dark.png` | Ikon sumber daya Dark Elixir | 100,10,32,32 |
| `res_gem.png` | Ikon sumber daya Gem | 140,10,32,32 |

## dialogs/
| filename | deskripsi elemen UI | ROI 1080x760 (x,y,w,h) |
|---|---|---|
| `dialog_max_level.png` | Dialog "Max Level" | 340,180,400,120 |
| `dialog_not_enough.png` | Dialog sumber daya tidak cukup | 340,180,400,120 |
| `dialog_hero_upgrade.png` | Dialog konfirmasi upgrade hero | 340,180,400,140 |
| `dialog_wall.png` | Dialog/ikon upgrade tembok | 340,180,400,120 |

## Catatan
- File `.png` yang belum ada akan dilewati secara otomatis oleh `AutoUpgradeAssets::load`
  (log `tracing::warn!`, tidak panic).
- Tambahkan varian bila diperlukan (mis. `upgrade_button+.png`) mengikuti konvensi template
  yang sudah dipakai (lihat `assets/templates/collect`, `assets/templates/upgrade`).