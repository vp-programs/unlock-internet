param(
    [string]$Src = $PSScriptRoot,
    [string]$Out = (Join-Path (Split-Path $PSScriptRoot -Parent) "icon.ico")
)
$files = Get-ChildItem $Src -Filter "icon*.png" |
    Sort-Object { [int]($_.BaseName -replace '\D', '') }
if (-not $files) { throw "no icon*.png found in $Src" }

$ms = New-Object IO.MemoryStream
$bw = New-Object IO.BinaryWriter($ms)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]$files.Count)

$offset = 6 + 16 * $files.Count
$entries = @()
foreach ($f in $files) {
    $bytes = [IO.File]::ReadAllBytes($f.FullName)
    $w = [int]($f.BaseName -replace '\D', '')
    $entries += , @($w, $bytes, $offset)
    $offset += $bytes.Length
}
foreach ($e in $entries) {
    $w = $e[0]
    $bw.Write([byte]$(if ($w -ge 256) { 0 } else { $w }))
    $bw.Write([byte]$(if ($w -ge 256) { 0 } else { $w }))
    $bw.Write([byte]0)
    $bw.Write([byte]0)
    $bw.Write([uint16]1)
    $bw.Write([uint16]32)
    $bw.Write([uint32]$e[1].Length)
    $bw.Write([uint32]$e[2])
}
foreach ($e in $entries) { $bw.Write($e[1]) }
$bw.Flush()
[IO.File]::WriteAllBytes($Out, $ms.ToArray())
Write-Output "OK: $Out ($($files.Count) sizes: $(($files | ForEach-Object { $_.BaseName }) -join ', '))"