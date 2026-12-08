# Installs a dukcut release on Windows (x86_64).
#
#   irm https://raw.githubusercontent.com/dukcut/dukcut/main/install.ps1 | iex
#   .\install.ps1 -Version v0.5.0 -Dir "$env:LOCALAPPDATA\dukcut\bin"
#
#   -Version TAG   or $env:DUKCUT_VERSION: a release tag, the latest release by default
#   -Dir DIR       or $env:DUKCUT_INSTALL_DIR: where to put dukcut.exe, %LOCALAPPDATA%\dukcut\bin by default
#
# Run again to update: it replaces dukcut.exe in DIR, and does nothing when that
# is already the release asked for. `dukcut update` runs this script, built
# into the binary, with -Dir set to where that dukcut.exe is.
#
# Optional: set $env:GITHUB_TOKEN (or $env:GH_TOKEN) to fetch via the GitHub API
# instead of direct release URLs (for example to avoid rate limits).
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$Dir = ""
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = "dukcut/dukcut"
if (-not $Version) {
    $Version = if ($env:DUKCUT_VERSION) { $env:DUKCUT_VERSION } else { "latest" }
}
if (-not $Dir) {
    if ($env:DUKCUT_INSTALL_DIR) {
        $Dir = $env:DUKCUT_INSTALL_DIR
    } elseif ($env:LOCALAPPDATA) {
        $Dir = Join-Path $env:LOCALAPPDATA "dukcut\bin"
    } else {
        $Dir = Join-Path $HOME ".local\bin"
    }
}
$Token = if ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } elseif ($env:GH_TOKEN) { $env:GH_TOKEN } else { "" }

function Fail([string]$Message) {
    throw "dukcut install: $Message"
}

$Arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if (-not [Environment]::Is64BitOperatingSystem -or $Arch -ne "AMD64") {
    Fail "there are Windows builds for 64-bit x86_64 (AMD64), not $Arch; see the README to build from source"
}

$Target = "x86_64-pc-windows-gnu"
$Archive = "dukcut-$Target"
$ExePath = Join-Path $Dir "dukcut.exe"

function Test-AlreadyInstalled([string]$Tag) {
    if (-not $Tag -or -not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
        return $false
    }
    $Expected = "dukcut $($Tag.TrimStart('v'))"
    try {
        $Current = (& $ExePath --version 2>$null | Select-Object -First 1)
        if ($Current -and $Current.Trim() -eq $Expected) {
            Write-Output "$Expected is already installed in $ExePath"
            return $true
        }
    } catch {
        # Broken binary; proceed with install.
    }
    return $false
}

$Work = Join-Path ([System.IO.Path]::GetTempPath()) ("dukcut-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $Work -Force | Out-Null

try {
    $ZipPath = Join-Path $Work "$Archive.zip"
    $ShaPath = Join-Path $Work "$Archive.zip.sha256"

    if (-not $Token) {
        if ($Version -eq "latest") {
            $Base = "https://github.com/$Repo/releases/latest/download"
            try {
                $Req = [System.Net.HttpWebRequest]::Create("https://github.com/$Repo/releases/latest")
                $Req.AllowAutoRedirect = $true
                $Req.Method = "HEAD"
                $Req.UserAgent = "dukcut-install"
                $Resp = $Req.GetResponse()
                $FinalUri = $Resp.ResponseUri.AbsoluteUri
                $Resp.Close()
                if ($FinalUri -match "/releases/tag/([^/?#]+)$") {
                    if (Test-AlreadyInstalled $Matches[1]) { return }
                }
            } catch {
                # If the lookup fails, the download below reports why.
            }
        } else {
            $Base = "https://github.com/$Repo/releases/download/$Version"
            if (Test-AlreadyInstalled $Version) { return }
        }
        foreach ($File in @("$Archive.zip", "$Archive.zip.sha256")) {
            $Url = "$Base/$File"
            $Dest = Join-Path $Work $File
            try {
                Invoke-WebRequest -Uri $Url -OutFile $Dest -UseBasicParsing -Headers @{ "User-Agent" = "dukcut-install" }
            } catch {
                Fail "could not download $Url (no such release?)"
            }
        }
    } else {
        $Api = "https://api.github.com/repos/$Repo"
        $ReleaseUrl = if ($Version -eq "latest") { "$Api/releases/latest" } else { "$Api/releases/tags/$Version" }
        $Headers = @{
            "Authorization" = "Bearer $Token"
            "Accept"        = "application/vnd.github+json"
            "User-Agent"    = "dukcut-install"
        }
        try {
            $Release = Invoke-RestMethod -Uri $ReleaseUrl -Headers $Headers
        } catch {
            Fail "could not read $ReleaseUrl (no such release, or the token cannot read $Repo)"
        }
        if (Test-AlreadyInstalled $Release.tag_name) { return }
        foreach ($File in @("$Archive.zip", "$Archive.zip.sha256")) {
            $Asset = $Release.assets | Where-Object { $_.name -eq $File } | Select-Object -First 1
            if (-not $Asset) {
                Fail "the release has no $File"
            }
            $Dest = Join-Path $Work $File
            $AssetHeaders = @{
                "Authorization" = "Bearer $Token"
                "Accept"        = "application/octet-stream"
                "User-Agent"    = "dukcut-install"
            }
            try {
                Invoke-WebRequest -Uri $Asset.url -OutFile $Dest -UseBasicParsing -Headers $AssetHeaders
            } catch {
                Fail "could not download $File"
            }
        }
    }

    $ExpectedHash = ((Get-Content -LiteralPath $ShaPath -Raw).Trim() -split "\s+")[0].ToLowerInvariant()
    $ActualHash = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if (-not $ExpectedHash -or $ActualHash -ne $ExpectedHash) {
        Fail "the download does not match its checksum"
    }

    Expand-Archive -LiteralPath $ZipPath -DestinationPath $Work -Force
    $ExtractedExe = Join-Path (Join-Path $Work $Archive) "dukcut.exe"
    if (-not (Test-Path -LiteralPath $ExtractedExe -PathType Leaf)) {
        Fail "the archive does not contain $Archive\dukcut.exe"
    }

    try {
        New-Item -ItemType Directory -Path $Dir -Force | Out-Null
    } catch {
        Fail "cannot write to $Dir; pick another place with -Dir, or run as a user who can"
    }

    # Windows allows renaming a running executable, so move any existing binary
    # aside before placing the new one (needed for `dukcut update`).
    $NewPath = Join-Path $Dir ".dukcut.new.exe"
    $OldPath = Join-Path $Dir ".dukcut.old.exe"
    Remove-Item -LiteralPath $OldPath -Force -ErrorAction SilentlyContinue
    Copy-Item -LiteralPath $ExtractedExe -Destination $NewPath -Force
    if (Test-Path -LiteralPath $ExePath -PathType Leaf) {
        Move-Item -LiteralPath $ExePath -Destination $OldPath -Force
    }
    Move-Item -LiteralPath $NewPath -Destination $ExePath -Force
    Remove-Item -LiteralPath $OldPath -Force -ErrorAction SilentlyContinue

    try {
        $Installed = (& $ExePath --version | Select-Object -First 1).Trim()
    } catch {
        Fail "$ExePath was installed but failed to run"
    }
    if (-not $Installed) {
        Fail "$ExePath was installed but produced no version output"
    }
    Write-Output "$Installed installed to $ExePath"

    $PathEntries = ($env:PATH -split ";") | ForEach-Object { $_.TrimEnd("\") }
    $NormalizedDir = $Dir.TrimEnd("\")
    if ($PathEntries -notcontains $NormalizedDir) {
        Write-Output ""
        Write-Output "$Dir is not on your PATH. Add it for your user in PowerShell:"
        Write-Output "  [Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';$Dir', 'User')"
    }
} finally {
    Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue
}
