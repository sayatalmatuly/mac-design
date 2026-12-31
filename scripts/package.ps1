$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (!$sdk) { throw 'Install the Windows SDK with MakeAppx.exe' }

cargo build --release --locked --manifest-path "$root\Cargo.toml" --target-dir "$root\target"
if ($LASTEXITCODE) { throw 'Release build failed' }

$layout = "$root\target\msix"
$package = "$root\target\glasshell.msix"
New-Item -ItemType Directory -Force -Path $layout | Out-Null
Copy-Item "$root\packaging\AppxManifest.xml","$root\packaging\Logo*.png","$root\target\release\glasshell.exe" $layout
$files = 'AppxManifest.xml','glasshell.exe','Logo44.png','Logo50.png','Logo150.png'
$map = "$root\target\msix-files.txt"
# Windows writes package metadata into registered layouts. Only ship our files.
@('[Files]'; foreach ($file in $files) { '"{0}\{1}" "{1}"' -f $layout,$file }) |
    Set-Content -Encoding Unicode $map
& $sdk.FullName pack /f $map /p $package /o
if ($LASTEXITCODE) { throw 'MSIX validation or packaging failed' }
