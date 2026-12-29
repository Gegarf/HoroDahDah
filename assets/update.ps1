param([int]$processId, [string]$downloadedPath, [string]$targetPath, [string]$sha256)
$ErrorActionPreference = 'Stop'
$preserveDownload = $false
try {
    Wait-Process -Id $processId -ErrorAction SilentlyContinue
    if ((Get-FileHash -LiteralPath $downloadedPath -Algorithm SHA256).Hash -ne $sha256) {
        throw 'L’empreinte SHA-256 du fichier téléchargé a changé.'
    }
    $preserveDownload = $true
    Move-Item -LiteralPath $downloadedPath -Destination $targetPath -Force
    $preserveDownload = $false
    Start-Process -FilePath $targetPath
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'HoroDahDah - mise à jour') | Out-Null
} finally {
    if (-not $preserveDownload) {
        Remove-Item -LiteralPath $downloadedPath -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}
