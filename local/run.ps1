# Usage:  .\local\run.ps1 server   (first window)
#         .\local\run.ps1 app      (second window)
param([ValidateSet('server', 'app')][string]$What = 'server')
$root = Split-Path $PSScriptRoot
if ($What -eq 'server') {
    if (-not $env:DATABASE_URL) { throw 'Set $env:DATABASE_URL to a TEST Postgres database first.' }
    $env:MAIL_DRY_RUN = 'true'          # codes and invites are printed here, nothing is sent
    $env:MAILROOM_CONFIG = 'acme.toml'
    Push-Location $PSScriptRoot         # invite-preview.html is written here
    try { cargo run --manifest-path "$root\mailroom-server\Cargo.toml" } finally { Pop-Location }
} else {
    $saved = $env:APPDATA, $env:MAILROOM_SERVER
    $env:APPDATA = "$PSScriptRoot\appdata"   # keeps your real saved server address untouched
    $env:MAILROOM_SERVER = 'http://127.0.0.1:8787'
    try { cargo run --manifest-path "$root\Cargo.toml" } finally { $env:APPDATA, $env:MAILROOM_SERVER = $saved }
}
