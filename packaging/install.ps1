# Installs VlyGet for the current user, without administrator access. Running it again repairs or updates it.
# The README has the command for it. With the names of apps after it, those are installed as well.
#
# To remove VlyGet: vlyget uninstall vlyget
param([Parameter(ValueFromRemainingArguments)] [string[]] $Apps)

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # Windows PowerShell downloads very slowly while it shows progress
    $url = '{{URL}}'
    $sha256 = '{{SHA256}}'
    $commands = Join-Path $env:LOCALAPPDATA 'VlyGet\commands'
    $installed = Join-Path $env:LOCALAPPDATA 'VlyGet\apps\vlyget\current\vlyget.exe'

    $folder = Join-Path ([IO.Path]::GetTempPath()) "vlyget-$([guid]::NewGuid())"
    New-Item -ItemType Directory -Path $folder | Out-Null
    try {
        Write-Host 'Downloading VlyGet {{VERSION}}...'
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072 # TLS 1.2
        $zip = Join-Path $folder 'vlyget.zip'
        Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha256) {
            throw "The download isn't the file it should be, so nothing was installed. Try again later."
        }
        Expand-Archive -LiteralPath $zip -DestinationPath $folder

        # This VlyGet checks the signature of the package, and installs it like any other app. That also
        # adds it to the PATH and opens .vly files with it.
        try {
            & (Join-Path $folder 'vlyget.exe') install (Join-Path $folder 'vlyget.vly') --repair --yes --quiet
        } catch {
            throw "Windows didn't let VlyGet start: $($_.Exception.Message) Smart App Control or antivirus may have blocked it."
        }
        if ($LASTEXITCODE -eq 10 -and (Test-Path -LiteralPath $installed)) {
            Write-Host 'The VlyGet that you have stays as it is.' # it's newer, for example. The reason is above
        } elseif ($LASTEXITCODE -ne 0) {
            throw "VlyGet wasn't installed. The reason is above."
        } else {
            Write-Host 'VlyGet {{VERSION}} is installed. To see what it can do, run: vlyget help'
        }
    } finally {
        Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
    }

    # Other terminals get this when they're opened. This one is already open.
    if (($env:Path -split ';') -notcontains $commands) { $env:Path += ";$commands" }
    if ($Apps) { & $installed install @Apps }
}
