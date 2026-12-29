param(
    [int]$processId,
    [string]$targetPath,
    [string]$expectedHash
)

$ErrorActionPreference = 'Stop'
$staging = $PSScriptRoot
$download = Join-Path $staging 'HoroDahDah.new.exe'
$backup = Join-Path $staging 'HoroDahDah.secours.exe'
$restore = Join-Path $staging 'restore.exe'
$replaced = Join-Path $staging 'replaced.exe'
$failed = Join-Path $staging 'failed.exe'
$workingDirectory = [IO.Path]::GetDirectoryName($targetPath)
$ready = $false
$parentExited = $false
$keepBackup = $false
$message = $null
$mutex = $null
$ownsMutex = $false

function Invoke-WithRetry([scriptblock]$action) {
    for ($attempt = 1; $attempt -le 25; $attempt++) {
        try {
            & $action
            return
        } catch {
            if ($attempt -eq 25) { throw }
            Start-Sleep -Milliseconds 400
        }
    }
}

try {
    $parentProcess = Get-Process -Id $processId
    # Ouvrir le handle avant le signal pour attendre ce processus précis.
    $null = $parentProcess.Handle
    $hasher = [Security.Cryptography.SHA256]::Create()
    try {
        $mutexId = [BitConverter]::ToString(
            $hasher.ComputeHash([Text.Encoding]::Unicode.GetBytes($targetPath.ToUpperInvariant()))
        ).Replace('-', '')
    } finally {
        $hasher.Dispose()
    }
    $mutex = [Threading.Mutex]::new($false, ('Local\HoroDahDah.Update.' + $mutexId))
    try {
        $ownsMutex = $mutex.WaitOne(0)
    } catch [Threading.AbandonedMutexException] {
        $ownsMutex = $true
    }
    if (-not $ownsMutex) { throw 'Une mise à jour est déjà en cours pour cet exécutable.' }

    if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $expectedHash) {
        throw "L’empreinte SHA-256 du fichier téléchargé ne correspond pas."
    }
    [IO.File]::Copy($targetPath, $backup)
    $originalHash = (Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash

    [IO.File]::WriteAllText((Join-Path $staging 'ready'), 'ready')
    $ready = $true
    if (-not $parentProcess.WaitForExit(30000)) {
        throw "HoroDahDah n’a pas quitté à temps. L’installation a été annulée."
    }
    $parentExited = $true

    Invoke-WithRetry {
        if (-not [IO.File]::Exists($targetPath)) {
            throw "L’exécutable en place est introuvable."
        }
        [IO.File]::Replace($download, $targetPath, $replaced)
    }
    $newProcess = Start-Process -FilePath $targetPath -WorkingDirectory $workingDirectory -PassThru
    if ($newProcess.WaitForExit(2000)) {
        throw "La nouvelle version s’est fermée au démarrage."
    }
} catch {
    $message = "Échec de la mise à jour. $($_.Exception.Message)"
    if (-not $ready) {
        [IO.File]::WriteAllText((Join-Path $staging 'startup-error.txt'), $message)
    } elseif ($parentExited) {
        try {
            Invoke-WithRetry {
                if ([IO.File]::Exists($targetPath)) {
                    if ((Get-FileHash -LiteralPath $targetPath -Algorithm SHA256).Hash -ne $originalHash) {
                        [IO.File]::Copy($backup, $restore, $true)
                        [IO.File]::Replace($restore, $targetPath, $failed)
                    }
                } else {
                    [IO.File]::Copy($backup, $restore, $true)
                    [IO.File]::Move($restore, $targetPath)
                }
            }
            Start-Process -FilePath $targetPath -WorkingDirectory $workingDirectory
            $message += "`nL’ancienne version a été relancée."
        } catch {
            $keepBackup = $true
            $message += "`nLa restauration automatique a échoué. Copie de secours : $backup"
            try {
                Start-Process -FilePath $backup -WorkingDirectory $workingDirectory
                $message += "`nLa copie de secours a été lancée."
            } catch {
                $message += "`nImpossible de lancer la copie de secours : $($_.Exception.Message)"
            }
        }
    }
} finally {
    if ($ready) {
        if ($keepBackup) {
            foreach ($path in @($download, $restore, $replaced, $failed, $PSCommandPath, (Join-Path $staging 'ready'))) {
                Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
            }
        } else {
            Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    if ($ownsMutex) { $mutex.ReleaseMutex() }
    if ($null -ne $mutex) { $mutex.Dispose() }
}

if ($ready -and $message) {
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($message, 'HoroDahDah - mise à jour') | Out-Null
}
if ($message) { exit 1 }
