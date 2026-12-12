Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::SetUnhandledExceptionMode([System.Windows.Forms.UnhandledExceptionMode]::CatchException)

$script:root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$script:sceneryPath = (Resolve-Path (Join-Path $script:root "crates\xbemod-core\src\village\scenery.rs")).Path
$script:stoneDir = (Resolve-Path (Join-Path $script:root "assets\templates\villagesize\stone")).Path
$script:treeDir = (Resolve-Path (Join-Path $script:root "assets\templates\villagesize\tree")).Path
$script:rawDir = Join-Path $script:root "Logs\scenery_raw"
[void](New-Item -ItemType Directory -Force -Path $script:rawDir)

$script:st = @{
  bmp = $null
  sceneries = @()
  filtered = @()
  step = 0
  stone = $null
  tree = $null
  dTop = $null
  dRight = $null
  dBottom = $null
  dLeft = $null
}

function Get-AdbServerPort {
  if (-not [string]::IsNullOrWhiteSpace($env:XBEMOD_ADB_SERVER_PORT)) { return $env:XBEMOD_ADB_SERVER_PORT.Trim() }
  if (-not [string]::IsNullOrWhiteSpace($env:ANDROID_ADB_SERVER_PORT)) { return $env:ANDROID_ADB_SERVER_PORT.Trim() }
  return "5039"
}

function Find-MuMuPaths {
  $candidates = @("C:\Program Files\Netease\MuMuPlayerGlobal-12.0", "C:\Program Files (x86)\Netease\MuMuPlayerGlobal-12.0")
  foreach ($base in @("C:\Program Files\Netease", "C:\Program Files (x86)\Netease")) {
    if (Test-Path $base) {
      Get-ChildItem $base -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "MuMuPlayerGlobal-*" } | ForEach-Object { $candidates += $_.FullName }
    }
  }
  foreach ($dir in $candidates) {
    $mgr = Join-Path $dir "nx_main\MuMuManager.exe"
    $adb = Join-Path $dir "shell\adb.exe"
    if ((Test-Path $mgr) -and (Test-Path $adb)) { return @{ mgr = $mgr; adb = $adb } }
  }
  return $null
}

function Load-SceneryList {
  $txt = [IO.File]::ReadAllText($script:sceneryPath)
  $rx = [regex]("SceneryRef\s*\{\s*code:\s*""([^""]+)"",\s*name:\s*""([^""]+)"",\s*stone2tree_dist:\s*([0-9.]+),\s*diamond_left:\s*(-?\d+),\s*diamond_right:\s*(-?\d+),\s*diamond_top:\s*(-?\d+),\s*diamond_bottom:\s*(-?\d+),\s*calibrated_1080:\s*(true|false)\s*\}")
  $list = New-Object System.Collections.ArrayList
  foreach ($m in $rx.Matches($txt)) {
    [void]$list.Add([PSCustomObject]@{
      code = $m.Groups[1].Value
      name = $m.Groups[2].Value
      dist = [double]::Parse($m.Groups[3].Value, [System.Globalization.CultureInfo]::InvariantCulture)
      left = [int]$m.Groups[4].Value
      right = [int]$m.Groups[5].Value
      top = [int]$m.Groups[6].Value
      bottom = [int]$m.Groups[7].Value
      cal = ($m.Groups[8].Value -eq "true")
    })
  }
  $script:st.sceneries = $list.ToArray()
}

function Load-BitmapSafe([byte[]]$bytes) {
  $ms = New-Object System.IO.MemoryStream(,$bytes)
  $tmp = [System.Drawing.Bitmap]::FromStream($ms)
  $bmp = New-Object System.Drawing.Bitmap($tmp.Width, $tmp.Height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.DrawImage($tmp, 0, 0, $tmp.Width, $tmp.Height)
  $g.Dispose()
  $tmp.Dispose()
  $ms.Dispose()
  return $bmp
}

function Capture-MuMuBytes([string]$instanceIdx) {
  $paths = Find-MuMuPaths
  if ($null -eq $paths) { throw "MuMuManager.exe / adb.exe tidak ditemukan." }
  $port = Get-AdbServerPort
  $adbJson = & $paths.mgr adb -v $instanceIdx 2>$null | Out-String
  $serial = ""
  try {
    $obj = $adbJson | ConvertFrom-Json
    if ($obj.adb_host -and $obj.adb_port) { $serial = "$($obj.adb_host):$($obj.adb_port)" }
    elseif ($obj.serial) { $serial = "$($obj.serial)" }
  } catch {}
  if ([string]::IsNullOrWhiteSpace($serial)) { throw "Instance $instanceIdx tidak running / serial ADB tidak terdeteksi." }

  $env:ANDROID_ADB_SERVER_PORT = $port
  & $paths.adb disconnect $serial 2>$null | Out-Null
  & $paths.adb connect $serial 2>$null | Out-Null
  & $paths.adb -s $serial wait-for-device 2>$null | Out-Null

  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $paths.adb
  $psi.Arguments = "-s $serial exec-out screencap -p"
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.EnvironmentVariables["ANDROID_ADB_SERVER_PORT"] = $port

  $proc = [System.Diagnostics.Process]::Start($psi)
  $ms = New-Object System.IO.MemoryStream
  $proc.StandardOutput.BaseStream.CopyTo($ms)
  $err = $proc.StandardError.ReadToEnd()
  $proc.WaitForExit()
  $bytes = $ms.ToArray()
  $ms.Dispose()
  if ($proc.ExitCode -ne 0 -or $bytes.Length -lt 100) { throw "screencap gagal ($serial): $err" }
  return @{ bytes = $bytes; serial = $serial; port = $port }
}

function Crop-CenterBitmap([System.Drawing.Bitmap]$src, [int]$cx, [int]$cy, [int]$w, [int]$h) {
  if ($null -eq $src) { return $null }
  $x0 = [Math]::Max(0, [Math]::Min($src.Width - $w, $cx - [int]([Math]::Floor($w / 2.0))))
  $y0 = [Math]::Max(0, [Math]::Min($src.Height - $h, $cy - [int]([Math]::Floor($h / 2.0))))
  $rect = New-Object System.Drawing.Rectangle($x0, $y0, $w, $h)
  return $src.Clone($rect, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
}

$form = New-Object System.Windows.Forms.Form
$form.Text = "xbeMod Scenery Calibrator (1080x760)"
$form.Size = New-Object System.Drawing.Size(1430, 825)
$form.StartPosition = "CenterScreen"
$form.BackColor = [System.Drawing.Color]::FromArgb(24, 26, 32)
$form.ForeColor = [System.Drawing.Color]::FromArgb(235, 238, 245)
$form.AutoScaleMode = [System.Windows.Forms.AutoScaleMode]::None
$form.KeyPreview = $true
$form.Add_KeyDown({ if ($_.KeyCode -eq "Escape") { $form.Close() } })

[System.Windows.Forms.Application]::add_ThreadException({
  param($sender, $ev)
  if ($ev.Exception -is [System.Management.Automation.PipelineStoppedException]) { $form.Close() }
})

$leftPanel = New-Object System.Windows.Forms.Panel
$leftPanel.Dock = "Fill"
$leftPanel.AutoScroll = $true
$leftPanel.BackColor = [System.Drawing.Color]::FromArgb(16, 18, 22)
$form.Controls.Add($leftPanel)

$rightPanel = New-Object System.Windows.Forms.Panel
$rightPanel.Dock = "Right"
$rightPanel.Width = 325
$rightPanel.AutoScroll = $true
$rightPanel.Padding = New-Object System.Windows.Forms.Padding(10)
$rightPanel.BackColor = [System.Drawing.Color]::FromArgb(30, 33, 42)
$form.Controls.Add($rightPanel)

$pic = New-Object System.Windows.Forms.PictureBox
$pic.Location = New-Object System.Drawing.Point(0, 0)
$pic.Size = New-Object System.Drawing.Size(1080, 760)
$pic.SizeMode = "Normal"
$pic.BackColor = [System.Drawing.Color]::Black
$pic.Cursor = [System.Windows.Forms.Cursors]::Cross
$leftPanel.Controls.Add($pic)

$pi = $pic.GetType().GetProperty("DoubleBuffered", [System.Reflection.BindingFlags]"Instance,NonPublic")
if ($pi) { $pi.SetValue($pic, $true, $null) }

$y = 10
function Add-Lbl([string]$txt, [int]$x, [int]$yy, [int]$w, [int]$h, [System.Drawing.Color]$col) {
  $l = New-Object System.Windows.Forms.Label
  $l.Text = $txt
  $l.Location = New-Object System.Drawing.Point($x, $yy)
  $l.Size = New-Object System.Drawing.Size($w, $h)
  $l.ForeColor = $col
  $rightPanel.Controls.Add($l)
  return $l
}
function Add-Btn([string]$txt, [int]$x, [int]$yy, [int]$w, [int]$h, [System.Drawing.Color]$bg) {
  $b = New-Object System.Windows.Forms.Button
  $b.Text = $txt
  $b.Location = New-Object System.Drawing.Point($x, $yy)
  $b.Size = New-Object System.Drawing.Size($w, $h)
  $b.FlatStyle = "Flat"
  $b.BackColor = $bg
  $b.ForeColor = [System.Drawing.Color]::White
  $rightPanel.Controls.Add($b)
  return $b
}

$cText = [System.Drawing.Color]::FromArgb(235, 238, 245)
$cMuted = [System.Drawing.Color]::FromArgb(160, 170, 185)
$cBtn = [System.Drawing.Color]::FromArgb(55, 62, 78)
$cAccent = [System.Drawing.Color]::FromArgb(75, 110, 210)
$cGreen = [System.Drawing.Color]::FromArgb(40, 150, 90)

[void](Add-Lbl "1. Source Screenshot (1080x760)" 10 $y 295 18 $cMuted); $y += 20
[void](Add-Lbl "Inst:" 10 ($y + 4) 32 18 $cText)
$txtInst = New-Object System.Windows.Forms.TextBox
$txtInst.Text = "0"
$txtInst.Location = New-Object System.Drawing.Point(44, $y)
$txtInst.Size = New-Object System.Drawing.Size(34, 24)
$rightPanel.Controls.Add($txtInst)
$btnCap = Add-Btn "Capture MuMu" 84 $y 112 26 $cAccent
$btnLoad = Add-Btn "Load PNG" 200 $y 98 26 $cBtn
$y += 34

[void](Add-Lbl "2. Target Scenery" 10 $y 295 18 $cMuted); $y += 20
$chkOnlyTodo = New-Object System.Windows.Forms.CheckBox
$chkOnlyTodo.Text = "Tampilkan hanya yang belum calibrated (TODO)"
$chkOnlyTodo.Checked = $true
$chkOnlyTodo.Location = New-Object System.Drawing.Point(10, $y)
$chkOnlyTodo.Size = New-Object System.Drawing.Size(295, 20)
$rightPanel.Controls.Add($chkOnlyTodo); $y += 22

$cmbScenery = New-Object System.Windows.Forms.ComboBox
$cmbScenery.DropDownStyle = "DropDownList"
$cmbScenery.Location = New-Object System.Drawing.Point(10, $y)
$cmbScenery.Size = New-Object System.Drawing.Size(290, 24)
$rightPanel.Controls.Add($cmbScenery); $y += 26
$lblProgress = Add-Lbl "Calibrated: 0 / 58" 10 $y 295 18 $cMuted; $y += 24

[void](Add-Lbl "3. Klik 6 Titik di Gambar (otomatis lanjut)" 10 $y 295 18 $cMuted); $y += 20
$stepNames = @("1. Stone (merah)", "2. Tree (biru)", "3. Diamond Top", "4. Diamond Right", "5. Diamond Bottom", "6. Diamond Left")
$radios = @()
for ($i = 0; $i -lt 6; $i++) {
  $r = New-Object System.Windows.Forms.RadioButton
  $r.Text = $stepNames[$i]
  $r.Location = New-Object System.Drawing.Point(12, $y)
  $r.Size = New-Object System.Drawing.Size(290, 20)
  $r.Tag = $i
  if ($i -eq 0) { $r.Checked = $true }
  $r.Add_Click({ $script:st.step = [int]$this.Tag })
  $rightPanel.Controls.Add($r)
  $radios += $r
  $y += 21
}
$y += 4
$btnPrefill = Add-Btn "Prefill Ref Diamond" 10 $y 160 25 $cBtn
$btnClearPts = Add-Btn "Reset Titik" 176 $y 124 25 $cBtn
$y += 32

[void](Add-Lbl "4. 4x Loupe & Preview Crop" 10 $y 295 18 $cMuted); $y += 20
$picLoupe = New-Object System.Windows.Forms.PictureBox
$picLoupe.Location = New-Object System.Drawing.Point(10, $y)
$picLoupe.Size = New-Object System.Drawing.Size(120, 120)
$picLoupe.BorderStyle = "FixedSingle"
$picLoupe.BackColor = [System.Drawing.Color]::Black
$rightPanel.Controls.Add($picLoupe)

[void](Add-Lbl "Stone Crop" 140 $y 75 16 $cText)
[void](Add-Lbl "Tree Crop" 225 $y 75 16 $cText)
$picStonePrev = New-Object System.Windows.Forms.PictureBox
$picStonePrev.Location = New-Object System.Drawing.Point(140, ($y + 18))
$picStonePrev.Size = New-Object System.Drawing.Size(64, 64)
$picStonePrev.SizeMode = "Zoom"
$picStonePrev.BorderStyle = "FixedSingle"
$rightPanel.Controls.Add($picStonePrev)

$picTreePrev = New-Object System.Windows.Forms.PictureBox
$picTreePrev.Location = New-Object System.Drawing.Point(225, ($y + 18))
$picTreePrev.Size = New-Object System.Drawing.Size(64, 64)
$picTreePrev.SizeMode = "Zoom"
$picTreePrev.BorderStyle = "FixedSingle"
$rightPanel.Controls.Add($picTreePrev)

$lblCursor = Add-Lbl "Cursor: -" 140 ($y + 92) 165 20 $cMuted
$y += 126

[void](Add-Lbl "Stone WxH:" 10 ($y + 3) 68 18 $cText)
$numSW = New-Object System.Windows.Forms.NumericUpDown; $numSW.Minimum = 12; $numSW.Maximum = 48; $numSW.Value = 24; $numSW.Location = New-Object System.Drawing.Point(80, $y); $numSW.Size = New-Object System.Drawing.Size(44, 22); $rightPanel.Controls.Add($numSW)
$numSH = New-Object System.Windows.Forms.NumericUpDown; $numSH.Minimum = 12; $numSH.Maximum = 48; $numSH.Value = 24; $numSH.Location = New-Object System.Drawing.Point(128, $y); $numSH.Size = New-Object System.Drawing.Size(44, 22); $rightPanel.Controls.Add($numSH)
[void](Add-Lbl "Conf:" 182 ($y + 3) 34 18 $cText)
$numConf = New-Object System.Windows.Forms.NumericUpDown; $numConf.Minimum = 80; $numConf.Maximum = 98; $numConf.Value = 93; $numConf.Location = New-Object System.Drawing.Point(220, $y); $numConf.Size = New-Object System.Drawing.Size(48, 22); $rightPanel.Controls.Add($numConf)
$y += 26

[void](Add-Lbl "Tree WxH:" 10 ($y + 3) 68 18 $cText)
$numTW = New-Object System.Windows.Forms.NumericUpDown; $numTW.Minimum = 12; $numTW.Maximum = 48; $numTW.Value = 24; $numTW.Location = New-Object System.Drawing.Point(80, $y); $numTW.Size = New-Object System.Drawing.Size(44, 22); $rightPanel.Controls.Add($numTW)
$numTH = New-Object System.Windows.Forms.NumericUpDown; $numTH.Minimum = 12; $numTH.Maximum = 48; $numTH.Value = 24; $numTH.Location = New-Object System.Drawing.Point(128, $y); $numTH.Size = New-Object System.Drawing.Size(44, 22); $rightPanel.Controls.Add($numTH)
$y += 30

$lblSummary = Add-Lbl "Stone: -  |  Tree: -" 10 $y 295 54 $cText; $y += 58
$btnSave = Add-Btn "Save Templates + Update scenery.rs" 10 $y 290 32 $cGreen; $y += 38
$btnAudit = Add-Btn "Run Audit Test (cargo test)" 10 $y 290 26 $cBtn; $y += 32
$txtLog = New-Object System.Windows.Forms.TextBox
$txtLog.Multiline = $true
$txtLog.ReadOnly = $true
$txtLog.ScrollBars = "Vertical"
$txtLog.Location = New-Object System.Drawing.Point(10, $y)
$txtLog.Size = New-Object System.Drawing.Size(290, 95)
$txtLog.BackColor = [System.Drawing.Color]::FromArgb(18, 20, 26)
$txtLog.ForeColor = $cText
$rightPanel.Controls.Add($txtLog)

function Set-Status([string]$msg) {
  $txtLog.Text = $msg
}

function Get-SelectedScenery {
  $idx = $cmbScenery.SelectedIndex
  if ($idx -lt 0 -or $idx -ge $script:st.filtered.Count) { return $null }
  return $script:st.filtered[$idx]
}

function Refresh-Combo {
  $prevCode = $null
  $cur = Get-SelectedScenery
  if ($cur) { $prevCode = $cur.code }
  Load-SceneryList
  $calCount = ($script:st.sceneries | Where-Object { $_.cal }).Count
  $lblProgress.Text = "Calibrated: $calCount / $($script:st.sceneries.Count)"
  $cmbScenery.Items.Clear()
  $list = if ($chkOnlyTodo.Checked) { @($script:st.sceneries | Where-Object { -not $_.cal }) } else { @($script:st.sceneries) }
  $script:st.filtered = $list
  $selIdx = 0
  for ($i = 0; $i -lt $list.Count; $i++) {
    $s = $list[$i]
    $tag = if ($s.cal) { "OK" } else { "TODO" }
    [void]$cmbScenery.Items.Add("$($s.code) - $($s.name) [$tag]")
    if ($prevCode -and $s.code -eq $prevCode) { $selIdx = $i }
  }
  if ($list.Count -gt 0) { $cmbScenery.SelectedIndex = $selIdx }
}

function Update-PreviewsAndSummary {
  if ($picStonePrev.Image) { $picStonePrev.Image.Dispose(); $picStonePrev.Image = $null }
  if ($picTreePrev.Image) { $picTreePrev.Image.Dispose(); $picTreePrev.Image = $null }
  if ($script:st.bmp -and $script:st.stone) {
    $picStonePrev.Image = Crop-CenterBitmap $script:st.bmp $script:st.stone.X $script:st.stone.Y ([int]$numSW.Value) ([int]$numSH.Value)
  }
  if ($script:st.bmp -and $script:st.tree) {
    $picTreePrev.Image = Crop-CenterBitmap $script:st.bmp $script:st.tree.X $script:st.tree.Y ([int]$numTW.Value) ([int]$numTH.Value)
  }
  $sTxt = if ($script:st.stone) { "($($script:st.stone.X),$($script:st.stone.Y))" } else { "-" }
  $tTxt = if ($script:st.tree) { "($($script:st.tree.X),$($script:st.tree.Y))" } else { "-" }
  $dTxt = "-"
  if ($script:st.stone -and $script:st.tree) {
    $dx = $script:st.tree.X - $script:st.stone.X
    $dy = $script:st.tree.Y - $script:st.stone.Y
    $dist = [Math]::Sqrt($dx * $dx + $dy * $dy)
    $dTxt = $dist.ToString("F2", [System.Globalization.CultureInfo]::InvariantCulture)
  }
  $lV = if ($null -ne $script:st.dLeft) { $script:st.dLeft } else { "-" }
  $rV = if ($null -ne $script:st.dRight) { $script:st.dRight } else { "-" }
  $tV = if ($null -ne $script:st.dTop) { $script:st.dTop } else { "-" }
  $bV = if ($null -ne $script:st.dBottom) { $script:st.dBottom } else { "-" }
  $lblSummary.Text = "Stone: $sTxt  |  Tree: $tTxt`r`nDist: $dTxt`r`nDiamond L=$lV R=$rV T=$tV B=$bV"
  $pic.Invalidate()
}

function Select-Step([int]$idx) {
  $script:st.step = $idx
  for ($i = 0; $i -lt $radios.Count; $i++) { $radios[$i].Checked = ($i -eq $idx) }
}

$pic.Add_Paint({
  param($sender, $e)
  try {
    $g = $e.Graphics
    if ($script:st.bmp) {
      $g.DrawImage($script:st.bmp, 0, 0, $script:st.bmp.Width, $script:st.bmp.Height)
    }
    $penStoneReg = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(140, 255, 80, 80), 1)
    $penStoneReg.DashStyle = [System.Drawing.Drawing2D.DashStyle]::Dash
    $g.DrawRectangle($penStoneReg, 0, 380, 420, 320)
    $penTreeReg = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(140, 80, 180, 255), 1)
    $penTreeReg.DashStyle = [System.Drawing.Drawing2D.DashStyle]::Dash
    $g.DrawRectangle($penTreeReg, 380, 0, 700, 280)
    $penStoneReg.Dispose(); $penTreeReg.Dispose()

    if ($script:st.stone) {
      $sx = $script:st.stone.X; $sy = $script:st.stone.Y
      $sw = [int]$numSW.Value; $sh = [int]$numSH.Value
      $x0 = $sx - [int]([Math]::Floor($sw / 2.0)); $y0 = $sy - [int]([Math]::Floor($sh / 2.0))
      $p = New-Object System.Drawing.Pen([System.Drawing.Color]::Red, 2)
      $g.DrawRectangle($p, $x0, $y0, $sw, $sh)
      $g.DrawLine($p, $sx - 8, $sy, $sx + 8, $sy); $g.DrawLine($p, $sx, $sy - 8, $sx, $sy + 8)
      $p.Dispose()
    }
    if ($script:st.tree) {
      $tx = $script:st.tree.X; $ty = $script:st.tree.Y
      $tw = [int]$numTW.Value; $th = [int]$numTH.Value
      $x0 = $tx - [int]([Math]::Floor($tw / 2.0)); $y0 = $ty - [int]([Math]::Floor($th / 2.0))
      $p = New-Object System.Drawing.Pen([System.Drawing.Color]::DeepSkyBlue, 2)
      $g.DrawRectangle($p, $x0, $y0, $tw, $th)
      $g.DrawLine($p, $tx - 8, $ty, $tx + 8, $ty); $g.DrawLine($p, $tx, $ty - 8, $tx, $ty + 8)
      $p.Dispose()
    }
    if ($script:st.stone -and $script:st.tree) {
      $p = New-Object System.Drawing.Pen([System.Drawing.Color]::Gold, 1)
      $g.DrawLine($p, $script:st.stone.X, $script:st.stone.Y, $script:st.tree.X, $script:st.tree.Y)
      $p.Dispose()
    }
    if ($null -ne $script:st.dLeft -and $null -ne $script:st.dRight -and $null -ne $script:st.dTop -and $null -ne $script:st.dBottom) {
      $l = [int]$script:st.dLeft; $r = [int]$script:st.dRight; $t = [int]$script:st.dTop; $b = [int]$script:st.dBottom
      $mx = [int](($l + $r) / 2); $my = [int](($t + $b) / 2)
      $p = New-Object System.Drawing.Pen([System.Drawing.Color]::Lime, 2)
      $g.DrawLine($p, $mx, $t, $r, $my)
      $g.DrawLine($p, $r, $my, $mx, $b)
      $g.DrawLine($p, $mx, $b, $l, $my)
      $g.DrawLine($p, $l, $my, $mx, $t)
      $p.Dispose()
    }
  } catch [System.Management.Automation.PipelineStoppedException] {
    $form.Close()
  } catch {
    Set-Status "Paint err: $($_.Exception.Message)"
  }
})

$pic.Add_MouseMove({
  param($sender, $e)
  try {
    $lblCursor.Text = "Cursor: ($($e.X), $($e.Y))"
    if ($null -eq $script:st.bmp) { return }
    $loupe = New-Object System.Drawing.Bitmap(120, 120)
    $g = [System.Drawing.Graphics]::FromImage($loupe)
    $g.Clear([System.Drawing.Color]::Black)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Half
    $srcRect = New-Object System.Drawing.Rectangle(($e.X - 15), ($e.Y - 15), 30, 30)
    $dstRect = New-Object System.Drawing.Rectangle(0, 0, 120, 120)
    $g.DrawImage($script:st.bmp, $dstRect, $srcRect, [System.Drawing.GraphicsUnit]::Pixel)
    $p = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(180, 255, 255, 0), 1)
    $g.DrawLine($p, 60, 0, 60, 120); $g.DrawLine($p, 0, 60, 120, 60)
    $p.Dispose(); $g.Dispose()
    if ($picLoupe.Image) { $picLoupe.Image.Dispose() }
    $picLoupe.Image = $loupe
  } catch [System.Management.Automation.PipelineStoppedException] {
    $form.Close()
  } catch {}
})

$pic.Add_MouseClick({
  param($sender, $e)
  try {
    if ($null -eq $script:st.bmp) { return }
    $x = $e.X; $y = $e.Y
    switch ($script:st.step) {
      0 { $script:st.stone = New-Object System.Drawing.Point($x, $y); Select-Step 1 }
      1 { $script:st.tree = New-Object System.Drawing.Point($x, $y); Select-Step 2 }
      2 { $script:st.dTop = $y; Select-Step 3 }
      3 { $script:st.dRight = $x; Select-Step 4 }
      4 { $script:st.dBottom = $y; Select-Step 5 }
      5 { $script:st.dLeft = $x; Select-Step 0 }
    }
    Update-PreviewsAndSummary
  } catch [System.Management.Automation.PipelineStoppedException] {
    $form.Close()
  } catch {
    Set-Status "Click err: $($_.Exception.Message)"
  }
})

$btnCap.Add_Click({
  try {
    $res = Capture-MuMuBytes $txtInst.Text.Trim()
    $newBmp = Load-BitmapSafe $res.bytes
    if ($script:st.bmp) { $script:st.bmp.Dispose() }
    $script:st.bmp = $newBmp
    $lastPath = Join-Path $script:rawDir "last_capture.png"
    [IO.File]::WriteAllBytes($lastPath, $res.bytes)
    $pic.Size = New-Object System.Drawing.Size($newBmp.Width, $newBmp.Height)
    $pic.Invalidate()
    $warn = if ($newBmp.Width -ne 1080 -or $newBmp.Height -ne 760) { " PERINGATAN: ukuran bukan 1080x760!" } else { "" }
    Set-Status "Captured $($newBmp.Width)x$($newBmp.Height) dari $($res.serial) (port $($res.port)).$warn"
  } catch {
    Set-Status "Capture error: $($_.Exception.Message)"
  }
})

$btnLoad.Add_Click({
  $dlg = New-Object System.Windows.Forms.OpenFileDialog
  $dlg.Filter = "PNG Images (*.png)|*.png"
  $dlg.InitialDirectory = $script:root
  if ($dlg.ShowDialog() -eq "OK") {
    try {
      $bytes = [IO.File]::ReadAllBytes($dlg.FileName)
      $newBmp = Load-BitmapSafe $bytes
      if ($script:st.bmp) { $script:st.bmp.Dispose() }
      $script:st.bmp = $newBmp
      $pic.Size = New-Object System.Drawing.Size($newBmp.Width, $newBmp.Height)
      $pic.Invalidate()
      Set-Status "Loaded $($dlg.FileName) ($($newBmp.Width)x$($newBmp.Height))"
    } catch {
      Set-Status "Load error: $($_.Exception.Message)"
    }
  }
})

$btnPrefill.Add_Click({
  $s = Get-SelectedScenery
  if ($null -eq $s) { return }
  $scale = if ($s.cal) { 1.0 } else { 675.36 / 592.24 }
  $script:st.dLeft = [int][Math]::Round($s.left * $scale)
  $script:st.dRight = [int][Math]::Round($s.right * $scale)
  $script:st.dTop = [int][Math]::Round($s.top * $scale)
  $script:st.dBottom = [int][Math]::Round($s.bottom * $scale)
  Update-PreviewsAndSummary
  Set-Status "Prefill diamond dari referensi $($s.code) (scale=$([Math]::Round($scale, 3)))."
})

$btnClearPts.Add_Click({
  $script:st.stone = $null; $script:st.tree = $null
  $script:st.dTop = $null; $script:st.dRight = $null; $script:st.dBottom = $null; $script:st.dLeft = $null
  Select-Step 0
  Update-PreviewsAndSummary
})

$numSW.Add_ValueChanged({ Update-PreviewsAndSummary })
$numSH.Add_ValueChanged({ Update-PreviewsAndSummary })
$numTW.Add_ValueChanged({ Update-PreviewsAndSummary })
$numTH.Add_ValueChanged({ Update-PreviewsAndSummary })
$chkOnlyTodo.Add_CheckedChanged({ Refresh-Combo })

$btnSave.Add_Click({
  $sc = Get-SelectedScenery
  if ($null -eq $sc) { Set-Status "Pilih scenery dulu."; return }
  if ($null -eq $script:st.bmp) { Set-Status "Capture atau load PNG 1080x760 dulu."; return }
  if ($script:st.bmp.Width -ne 1080 -or $script:st.bmp.Height -ne 760) { Set-Status "Gambar harus 1080x760."; return }
  if ($null -eq $script:st.stone -or $null -eq $script:st.tree) { Set-Status "Titik Stone dan Tree wajib diisi."; return }
  if ($null -eq $script:st.dLeft -or $null -eq $script:st.dRight -or $null -eq $script:st.dTop -or $null -eq $script:st.dBottom) { Set-Status "Keempat titik Diamond (Top/Right/Bottom/Left) wajib diisi."; return }

  $sx = $script:st.stone.X; $sy = $script:st.stone.Y
  $tx = $script:st.tree.X; $ty = $script:st.tree.Y
  if ($sx -lt 0 -or $sx -gt 420 -or $sy -lt 380 -or $sy -gt 700) { Set-Status "Stone ($sx,$sy) di luar STONE_REGION (0,380,420,700)!"; return }
  if ($tx -lt 380 -or $tx -gt 1080 -or $ty -lt 0 -or $ty -gt 280) { Set-Status "Tree ($tx,$ty) di luar TREE_REGION (380,0,1080,280)!"; return }
  $dl = [int]$script:st.dLeft; $dr = [int]$script:st.dRight; $dt = [int]$script:st.dTop; $db = [int]$script:st.dBottom
  if ($dl -ge $dr -or $dt -ge $db -or $dr -lt 860) { Set-Status "Diamond tidak valid (butuh L<R, T<B, R>=860)."; return }

  $code = $sc.code
  $conf = [int]$numConf.Value
  $sw = [int]$numSW.Value; $sh = [int]$numSH.Value
  $tw = [int]$numTW.Value; $th = [int]$numTH.Value

  $sCrop = Crop-CenterBitmap $script:st.bmp $sx $sy $sw $sh
  $tCrop = Crop-CenterBitmap $script:st.bmp $tx $ty $tw $th

  Get-ChildItem $script:stoneDir -Filter "*.png" | Where-Object { $_.Name -match "^stone$code-" } | Remove-Item -Force
  Get-ChildItem $script:treeDir -Filter "*.png" | Where-Object { $_.Name -match "^tree$code-" } | Remove-Item -Force

  $sFile = Join-Path $script:stoneDir "stone$code-$sx-$sy`_0_$conf.png"
  $tFile = Join-Path $script:treeDir "tree$code-$tx-$ty`_0_$conf.png"
  $sCrop.Save($sFile, [System.Drawing.Imaging.ImageFormat]::Png)
  $tCrop.Save($tFile, [System.Drawing.Imaging.ImageFormat]::Png)
  $sCrop.Dispose(); $tCrop.Dispose()

  $rawFile = Join-Path $script:rawDir "$code.png"
  $script:st.bmp.Save($rawFile, [System.Drawing.Imaging.ImageFormat]::Png)

  $dx = $tx - $sx; $dy = $ty - $sy
  $distStr = ([Math]::Sqrt($dx * $dx + $dy * $dy)).ToString("F2", [System.Globalization.CultureInfo]::InvariantCulture)

  $scText = [IO.File]::ReadAllText($script:sceneryPath)
  $lineRx = [regex]("SceneryRef\s*\{\s*code:\s*""$([regex]::Escape($code))""[^\r\n]*\},")
  if (-not $lineRx.IsMatch($scText)) { Set-Status "Baris $code tidak ditemukan di scenery.rs!"; return }
  $newLine = "SceneryRef { code: ""$code"", name: ""$($sc.name)"", stone2tree_dist: $distStr, diamond_left: $dl, diamond_right: $dr, diamond_top: $dt, diamond_bottom: $db, calibrated_1080: true },"
  $scText = $lineRx.Replace($scText, $newLine, 1)
  $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
  [IO.File]::WriteAllText($script:sceneryPath, $scText, $utf8NoBom)

  Refresh-Combo
  Set-Status "SAVED [$code] ($($sc.name)): dist=$distStr | stone=$sx,$sy | tree=$tx,$ty | D=($dl,$dr,$dt,$db)"
})

$btnAudit.Add_Click({
  Set-Status "Menjalankan cargo test audit_scenery_templates..."
  $form.Refresh()
  Push-Location $script:root
  $out = cargo test -p xbemod-core scenery_templates_consistent_with_calibrated_flags 2>&1 | Out-String
  $ec = $LASTEXITCODE
  Pop-Location
  if ($ec -eq 0) {
    Set-Status "AUDIT PASS (exit 0)!`r`n$out"
  } else {
    Set-Status "AUDIT FAIL (exit $ec):`r`n$out"
  }
})

Refresh-Combo
[void]$form.ShowDialog()