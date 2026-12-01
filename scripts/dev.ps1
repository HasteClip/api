# Run the server on this computer, for working on it, on Windows: what
# scripts/dev.sh does on macOS and Linux, with the same commands.
#
#   scripts\dev.ps1          the server, at http://127.0.0.1:8080 (the API and
#                            share pages) and http://localhost:8080 (the web
#                            app: another host, as in production). The web app
#                            is built first if it isn't yet (web\, with npm).
#   scripts\dev.ps1 test     the tests
#   scripts\dev.ps1 db       just the database
#   scripts\dev.ps1 s3       just the S3 server (versitygw, in .dev\s3)
#   scripts\dev.ps1 stop     stop the database and the S3 server
#
# The two hosts are dev.sh's the other way round. The server listens on IPv4
# only, and Windows takes two seconds to refuse a connection at ::1, which is
# where localhost is tried first: the app talks to 127.0.0.1, so it never
# waits for that.
#
# The database is a Postgres of its own in .dev\pg (port 54329, no password),
# made the first time. Its programs are found on PATH, in .dev\pgsql\bin (EDB's
# zip of them unpacked there) or where PostgreSQL is installed (winget install
# PostgreSQL.PostgreSQL.17). Sign-in codes are written to the log instead of
# emailed. Settings of your own (Stripe's test keys, a bucket) go in .dev\env
# as `export NAME=value` lines, as for dev.sh; see the README.
#
# Point the app at it with HASTECLIP_API=http://127.0.0.1:8080.
param([ValidateSet('run', 'test', 'db', 's3', 'stop')][string]$What = 'run')

$repo = Split-Path $PSScriptRoot -Parent
$dev = Join-Path $repo '.dev'
$ProgressPreference = 'SilentlyContinue'

# Run from a PowerShell window, the script shares the window's environment and
# folder: what it sets there is put back as it was when it's done.
$saved = @{}
function Set-DevEnv([string]$name, [string]$value) {
    if (-not $saved.ContainsKey($name)) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    [Environment]::SetEnvironmentVariable($name, $value)
}

function Stop-WithError([string]$why) {
    [Console]::Error.WriteLine($why)
    exit 1
}

function Test-Listening([int]$port) {
    $c = New-Object Net.Sockets.TcpClient
    try { return $c.ConnectAsync('127.0.0.1', $port).Wait(1000) } catch { return $false } finally { $c.Close() }
}

function Get-PgBin {
    $dirs = @()
    $found = Get-Command pg_ctl.exe -ErrorAction SilentlyContinue
    if ($found) { $dirs += Split-Path $found.Source }
    $dirs += Join-Path $dev 'pgsql\bin'
    $dirs += Get-ChildItem "$env:ProgramFiles\PostgreSQL\*\bin" -Directory -ErrorAction SilentlyContinue |
        Sort-Object { [int]($_.Parent.Name -replace '\D.*') } -Descending | ForEach-Object { $_.FullName }
    foreach ($d in $dirs) {
        if ($d -and (Test-Path (Join-Path $d 'pg_ctl.exe'))) { return $d }
    }
    Stop-WithError ("Postgres isn't installed (no pg_ctl.exe found). Install it (winget install " +
        "PostgreSQL.PostgreSQL.17), or unpack EDB's zip of its programs " +
        "(https://www.enterprisedb.com/download-postgresql-binaries) so that .dev\pgsql\bin has them.")
}

function Start-Db {
    $pg = Get-PgBin
    $data = Join-Path $dev 'pg'
    New-Item -ItemType Directory -Force $dev | Out-Null
    if (-not (Test-Path $data)) {
        $out = & (Join-Path $pg 'initdb.exe') -D $data -U postgres --auth=trust -E UTF8 --locale=C 2>&1
        if ($LASTEXITCODE) { $out | ForEach-Object { "$_" }; Stop-WithError 'initdb failed' }
    }
    & (Join-Path $pg 'pg_ctl.exe') -D $data status *> $null
    if ($LASTEXITCODE) {
        # pg_ctl in a hidden window of its own, waited for by itself: Postgres
        # outlives it, and mustn't hold this window's output open.
        $start = '-D "{0}" -o "-p 54329 -c listen_addresses=localhost" -l "{1}" -w start' -f $data, (Join-Path $dev 'pg.log')
        $p = Start-Process -FilePath (Join-Path $pg 'pg_ctl.exe') -ArgumentList $start -WindowStyle Hidden -PassThru
        $p.WaitForExit()
        if ($p.ExitCode) { Stop-WithError "Postgres didn't start: see .dev\pg.log" }
    }
    $has = & (Join-Path $pg 'psql.exe') -h localhost -p 54329 -U postgres -tAc "select 1 from pg_database where datname = 'hasteclip'"
    if ("$has".Trim() -ne '1') {
        & (Join-Path $pg 'createdb.exe') -h localhost -p 54329 -U postgres hasteclip
        if ($LASTEXITCODE) { Stop-WithError 'createdb failed' }
    }
}

# An S3 server of its own (versitygw, on disk in .dev\s3, port 9000), fetched
# the first time and checked against its published checksum, with the bucket
# made: sharing and cloud storage work as they do with the real bucket.
$VGW = 'v1.11.0'
function Start-S3 {
    $exe = Join-Path $dev 'bin\versitygw.exe'
    New-Item -ItemType Directory -Force (Join-Path $dev 'bin'), (Join-Path $dev 's3'), (Join-Path $dev 'versitygw-meta') | Out-Null
    if (-not (Test-Path $exe)) {
        $arch = 'Windows_x86_64'
        if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { $arch = 'Windows_arm64' }
        $base = "https://github.com/versity/versitygw/releases/download/$VGW"
        $tmp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
        New-Item -ItemType Directory $tmp | Out-Null
        try {
            & curl.exe -fsSL -o (Join-Path $tmp 'vgw.zip') "$base/versitygw_${VGW}_$arch.zip"
            if ($LASTEXITCODE) { Stop-WithError "Couldn't fetch versitygw" }
            & curl.exe -fsSL -o (Join-Path $tmp 'checksums.txt') "$base/checksums.txt"
            if ($LASTEXITCODE) { Stop-WithError "Couldn't fetch versitygw's checksums" }
            $want = foreach ($line in Get-Content (Join-Path $tmp 'checksums.txt')) {
                if ($line -like "*_$arch.zip") { ($line -split '\s+')[0] }
            }
            $got = (Get-FileHash (Join-Path $tmp 'vgw.zip') -Algorithm SHA256).Hash
            if (-not $want -or $want -ne $got) { Stop-WithError "versitygw's checksum doesn't match" }
            Expand-Archive (Join-Path $tmp 'vgw.zip') -DestinationPath $tmp
            Copy-Item (Get-ChildItem $tmp -Recurse -Filter versitygw.exe | Select-Object -First 1).FullName $exe
        } finally {
            Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    if (-not (Test-Listening 9000)) {
        # Windows has no extended attributes, so what versitygw keeps about each
        # file goes in a folder of its own (--sidecar), whose name mustn't start
        # with s3: it would be taken for a folder inside .dev\s3. It's started
        # through cmd, which writes its log: started from here with its output
        # sent to a file, it would hold this window's output open too.
        $run = '""{0}" --port 127.0.0.1:9000 --access devaccess --secret devsecret12345 posix --sidecar "{1}" --object-lock-mode local "{2}" > "{3}" 2>&1"' -f
            $exe, (Join-Path $dev 'versitygw-meta'), (Join-Path $dev 's3'), (Join-Path $dev 's3.log')
        Start-Process -FilePath cmd.exe -ArgumentList '/d', '/s', '/c', $run -WindowStyle Hidden
        for ($i = 0; $i -lt 20 -and -not (Test-Listening 9000); $i++) { Start-Sleep -Milliseconds 250 }
        if (-not (Test-Listening 9000)) { Stop-WithError "The S3 server didn't start: see .dev\s3.log" }
    }
    $made = & curl.exe -s -o NUL -w '%{http_code}' -X PUT --aws-sigv4 'aws:amz:us-east-1:s3' `
        --user 'devaccess:devsecret12345' 'http://127.0.0.1:9000/hasteclip-dev'
    if ($made -ne '200' -and $made -ne '409') { Stop-WithError "Couldn't make the bucket (HTTP $made)" }
}

function Stop-Dev {
    & (Join-Path (Get-PgBin) 'pg_ctl.exe') -D (Join-Path $dev 'pg') stop
    $exe = Join-Path $dev 'bin\versitygw.exe'
    Get-Process versitygw -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
}

$code = 0
Push-Location $repo
try {
    switch ($What) {
        'db' { Start-Db }
        's3' { Start-S3 }
        'stop' { Stop-Dev }
        'test' {
            Start-Db
            Set-DevEnv 'DATABASE_URL' 'postgres://postgres@localhost:54329/postgres'
            cargo test
            $code = $LASTEXITCODE
        }
        'run' {
            Start-Db
            Set-DevEnv 'DATABASE_URL' 'postgres://postgres@localhost:54329/hasteclip'
            Set-DevEnv 'SHARE_URL' 'http://127.0.0.1:8080'
            Set-DevEnv 'APP_URL' 'http://localhost:8080'
            if (-not (Test-Path (Join-Path $repo 'web\dist\index.html'))) {
                Push-Location (Join-Path $repo 'web')
                try {
                    npm ci --no-audit --no-fund
                    if ($LASTEXITCODE) { Stop-WithError 'npm ci failed' }
                    npm run build
                    if ($LASTEXITCODE) { Stop-WithError "The web app didn't build" }
                } finally {
                    Pop-Location
                }
            }
            Start-S3
            Set-DevEnv 'S3_ENDPOINT' 'http://127.0.0.1:9000'
            Set-DevEnv 'S3_REGION' 'us-east-1'
            Set-DevEnv 'S3_PATH_STYLE' '1'
            Set-DevEnv 'S3_BUCKET' 'hasteclip-dev'
            Set-DevEnv 'S3_ACCESS_KEY' 'devaccess'
            Set-DevEnv 'S3_SECRET_KEY' 'devsecret12345'
            # Cloud storage's master key: made once, kept in .dev.
            $keyFile = Join-Path $dev 'master-key'
            if (-not (Test-Path $keyFile)) {
                $bytes = New-Object byte[] 32
                [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
                [IO.File]::WriteAllText($keyFile, [Convert]::ToBase64String($bytes) + "`n")
            }
            Set-DevEnv 'MASTER_KEY' ([IO.File]::ReadAllText($keyFile).Trim())
            $own = Join-Path $dev 'env'
            if (Test-Path $own) {
                foreach ($line in Get-Content $own) {
                    if ($line -match '^\s*export\s+([A-Za-z_][A-Za-z0-9_]*)=(.*)$') {
                        Set-DevEnv $Matches[1] ($Matches[2].Trim().Trim('"').Trim("'"))
                    }
                }
            }
            Write-Host 'The API and share pages: http://127.0.0.1:8080   The web app: http://localhost:8080'
            cargo run
            $code = $LASTEXITCODE
        }
    }
} finally {
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    Pop-Location
}
exit $code
