# Draws cowbar's package logos into store\Assets: the bar's own start button, the "cowbar" pill,
# in the default theme (accent #cba6f7, text #1e1e2e, Cascadia Mono), on a transparent background.
# Run once (or after changing the look): powershell -File store\make-logos.ps1
Add-Type -AssemblyName System.Drawing
$out = Join-Path $PSScriptRoot "Assets"
New-Item -ItemType Directory -Force $out | Out-Null

$accent = [System.Drawing.ColorTranslator]::FromHtml("#cba6f7")
$text = [System.Drawing.ColorTranslator]::FromHtml("#1e1e2e")
$family = if ((New-Object System.Drawing.Text.InstalledFontCollection).Families.Name -contains "Cascadia Mono") { "Cascadia Mono" } else { "Consolas" }

# On the bar the pill is 13px text with 4px/3px padding and 3px corners: keep those proportions.
$padX = 4 / 13; $padY = 3 / 13; $corner = 3 / 13

function New-Logo([string]$name, [int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = "AntiAlias"
    $g.TextRenderingHint = "AntiAlias"
    $g.Clear([System.Drawing.Color]::Transparent)
    $fmt = [System.Drawing.StringFormat]::GenericTypographic

    # Size the text so the pill spans most of the width.
    $probe = New-Object System.Drawing.Font $family, 100, ([System.Drawing.FontStyle]::Bold), ([System.Drawing.GraphicsUnit]::Pixel)
    $m = $g.MeasureString("cowbar", $probe, 10000, $fmt)
    $size = 100 * ($w * 0.94) / ($m.Width + 2 * $padX * 100)
    $size = [Math]::Min($size, 100 * ($h * 0.9) / ($m.Height + 2 * $padY * 100))
    $font = New-Object System.Drawing.Font $family, ([float]$size), ([System.Drawing.FontStyle]::Bold), ([System.Drawing.GraphicsUnit]::Pixel)
    $tm = $g.MeasureString("cowbar", $font, 10000, $fmt)

    $pw = $tm.Width + 2 * $padX * $size
    $ph = $tm.Height + 2 * $padY * $size
    $px = ($w - $pw) / 2; $py = ($h - $ph) / 2
    $d = [Math]::Max(1, 2 * $corner * $size)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc([float]$px, [float]$py, [float]$d, [float]$d, 180, 90)
    $path.AddArc([float]($px + $pw - $d), [float]$py, [float]$d, [float]$d, 270, 90)
    $path.AddArc([float]($px + $pw - $d), [float]($py + $ph - $d), [float]$d, [float]$d, 0, 90)
    $path.AddArc([float]$px, [float]($py + $ph - $d), [float]$d, [float]$d, 90, 90)
    $path.CloseFigure()
    $g.FillPath((New-Object System.Drawing.SolidBrush $accent), $path)
    $g.DrawString("cowbar", $font, (New-Object System.Drawing.SolidBrush $text),
        [float]($px + $padX * $size), [float]($py + $padY * $size), $fmt)

    $g.Dispose()
    $bmp.Save((Join-Path $out $name), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

New-Logo "StoreLogo.png" 50 50
New-Logo "Square44x44Logo.png" 44 44
New-Logo "Square150x150Logo.png" 150 150
New-Logo "Wide310x150Logo.png" 310 150
# For the Store listing page itself (Partner Center asks for a 300x300 app tile icon).
New-Logo "StoreListing-300.png" 300 300
Write-Host "logos written to $out ($family)"
