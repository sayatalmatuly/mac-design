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
if (Compare-Object $files (Get-ChildItem $layout -Force).Name) { throw "Unexpected files in $layout" }
& $sdk.FullName pack /d $layout /p $package /o
if ($LASTEXITCODE) { throw 'MSIX validation or packaging failed' }
