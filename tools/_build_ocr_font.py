from PIL import Image
import os
import glob

os.makedirs("output", exist_ok=True)

# Ambil semua file .png di folder saat ini
png_files = glob.glob("*.png")

if not png_files:
    print("Tidak ada file .png ditemukan di folder ini.")
    exit()

for filepath in png_files:
    base_name = os.path.splitext(os.path.basename(filepath))[0]
    out_dir = os.path.join("output", base_name)
    os.makedirs(out_dir, exist_ok=True)

    img = Image.open(filepath).convert("RGBA")
    # Pakai max(R, G, B) supaya teks hijau/merah juga ikut terpotong bersih!
    w, h = img.size
    gray = Image.new("L", (w, h))
    for y in range(h):
        for x in range(w):
            r, g, b, _ = img.getpixel((x, y))
            gray.putpixel((x, y), max(r, g, b))

    # 1. Deteksi baris teks secara vertikal (atas -> bawah)
    row_has_text = [
        any(gray.getpixel((x, y)) >= 230 for x in range(w))
        for y in range(h)
    ]

    rows = []
    in_row = False
    y_start = 0
    for y in range(h + 1):
        active = y < h and row_has_text[y]
        if active and not in_row:
            in_row = True
            y_start = y
        elif not active and in_row:
            in_row = False
            if y - y_start >= 6:
                rows.append((y_start, y))

    idx = 0
    # 2. Potong karakter dari kiri -> kanan per baris
    for r_idx, (ry1, ry2) in enumerate(rows):
        row_gray = gray.crop((0, ry1, w, ry2))
        rw, rh = row_gray.size
        col_has_text = [
            any(row_gray.getpixel((x, y)) >= 230 for y in range(rh))
            for x in range(rw)
        ]

        in_char = False
        x_start = 0
        for x in range(rw + 1):
            active = x < rw and col_has_text[x]
            if active and not in_char:
                in_char = True
                x_start = x
            elif not active and in_char:
                in_char = False
                cw = x - x_start
                if cw >= 2:
                    char_gray = row_gray.crop((x_start, 0, x, rh))
                    ys = [cy for cy in range(rh) if any(char_gray.getpixel((cx, cy)) >= 230 for cx in range(cw))]
                    if ys:
                        yt, yb = min(ys), max(ys) + 1
                        final_img = Image.new("RGBA", (cw, yb - yt), (0, 0, 0, 255))
                        for cy in range(yt, yb):
                            for cx in range(cw):
                                if char_gray.getpixel((cx, cy)) >= 230:
                                    final_img.putpixel((cx, cy - yt), (255, 255, 255, 255))
                        final_img.save(os.path.join(out_dir, f"row{r_idx:02d}_char{idx:03d}.png"))
                        idx += 1

    print(f"[OK] {filepath} -> {idx} huruf disimpan ke 'output/{base_name}/'")
