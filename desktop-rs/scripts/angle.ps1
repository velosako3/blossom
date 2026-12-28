# SPDX-License-Identifier: AGPL-3.0-or-later
# Puts ANGLE (OpenGL ES on Direct3D 11) and its licence into a folder: the build that Avalonia publishes for its apps.
param([Parameter(Mandatory)][string]$To)
$ErrorActionPreference = 'Stop'
$version = '2.1.27548.20260419'
$package = Join-Path ([IO.Path]::GetTempPath()) "angle-$version.zip"
curl.exe -sSLo $package "https://api.nuget.org/v3-flatcontainer/avalonia.angle.windows.natives/$version/avalonia.angle.windows.natives.$version.nupkg"
if ((Get-FileHash $package).Hash -ne '76D67901097E9173D155EFC4C2B7D2C8E3122F2C2E0415028EB0C88478A386F9') { throw 'unexpected ANGLE package' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($package)
try {
    $files = @{ 'runtimes/win-x64/native/av_libglesv2.dll' = 'av_libglesv2.dll'; 'LICENSE' = 'ANGLE-LICENSE.txt' }
    foreach ($name in $files.Keys) {
        [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($name), (Join-Path (Resolve-Path $To) $files[$name]), $true)
    }
} finally { $zip.Dispose() }
Remove-Item $package
