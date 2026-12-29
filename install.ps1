# Installs Apex on Windows, or updates it:
#   irm https://shiva.computer/apex/install.ps1 | iex
& {
    $ErrorActionPreference = 'Stop'
    # In Windows PowerShell the progress bar takes longer than the download.
    $ProgressPreference = 'SilentlyContinue'
    $arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
    $zip = "$env:TEMP\apex.zip"
    $folder = "$env:LOCALAPPDATA\Programs\Apex"
    Invoke-WebRequest "https://github.com/shivajreddy/apex/releases/latest/download/apex-windows-$arch.zip" -OutFile $zip -UseBasicParsing

    # It runs as administrator, so this cannot end it.
    if (Get-Process apex -ErrorAction SilentlyContinue) {
        Write-Host 'Apex is running. Pick "Apex: Quit" in it, and this goes on by itself.'
        while (Get-Process apex -ErrorAction SilentlyContinue) { Start-Sleep -Milliseconds 300 }
    }
    New-Item $folder -ItemType Directory -Force | Out-Null
    # Expand-Archive does not load in every Windows PowerShell.
    & "$env:SystemRoot\System32\tar.exe" -xf $zip -C $folder
    if ($LASTEXITCODE) { throw 'The download could not be unpacked.' }
    Remove-Item $zip
    & "$folder\apex.exe"
    Write-Host 'Apex is installed. Ctrl+Esc shows it.'
}
