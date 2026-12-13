param(
    [int]$CornerRadius = 52
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$rawFile = Get-ChildItem (Join-Path $root "assets\app_icon_raw.*") -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $rawFile) {
    throw "File assets\app_icon_raw.png (atau .jpg) tidak ditemukan."
}

Add-Type -AssemblyName System.Drawing
$src = [System.Drawing.Image]::FromFile($rawFile.FullName)
$side = [Math]::Min($src.Width, $src.Height)
$cropX = [int](($src.Width - $side) / 2)
$cropY = [int](($src.Height - $side) / 2)

$square = New-Object System.Drawing.Bitmap(256, 256, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g1 = [System.Drawing.Graphics]::FromImage($square)
$g1.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g1.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
$g1.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
$g1.DrawImage(
    $src,
    (New-Object System.Drawing.Rectangle(0, 0, 256, 256)),
    (New-Object System.Drawing.Rectangle($cropX, $cropY, $side, $side)),
    [System.Drawing.GraphicsUnit]::Pixel
)
$g1.Dispose()
$src.Dispose()

$dst = New-Object System.Drawing.Bitmap(256, 256, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g2 = [System.Drawing.Graphics]::FromImage($dst)
$g2.Clear([System.Drawing.Color]::Transparent)
$g2.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g2.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic

if ($CornerRadius -gt 0) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $CornerRadius * 2
    $path.AddArc(0, 0, $d, $d, 180, 90)
    $path.AddArc(256 - $d, 0, $d, $d, 270, 90)
    $path.AddArc(256 - $d, 256 - $d, $d, $d, 0, 90)
    $path.AddArc(0, 256 - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    $g2.SetClip($path)
    $g2.DrawImage($square, 0, 0, 256, 256)
    $path.Dispose()
} else {
    $g2.DrawImage($square, 0, 0, 256, 256)
}
$g2.Dispose()
$square.Dispose()

$pngPath = Join-Path $root "assets\app_icon.png"
$dst.Save($pngPath, [System.Drawing.Imaging.ImageFormat]::Png)

$msPng = New-Object System.IO.MemoryStream
$dst.Save($msPng, [System.Drawing.Imaging.ImageFormat]::Png)
$pngBytes = $msPng.ToArray()
$msPng.Dispose()
$dst.Dispose()

$icoPath = Join-Path $root "assets\app_icon.ico"
$fs = [System.IO.File]::Create($icoPath)
$bw = New-Object System.IO.BinaryWriter($fs)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]1)
$bw.Write([byte]0)
$bw.Write([byte]0)
$bw.Write([byte]0)
$bw.Write([byte]0)
$bw.Write([uint16]1)
$bw.Write([uint16]32)
$bw.Write([uint32]$pngBytes.Length)
$bw.Write([uint32]22)
$bw.Write($pngBytes)
$bw.Close()
$fs.Close()

Write-Host "OK: updated $pngPath & $icoPath (CornerRadius=$CornerRadius)" -ForegroundColor Green