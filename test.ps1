# End-to-end access checks against a throwaway server and database. Run from this folder.
$ErrorActionPreference = 'Stop'
cargo build --manifest-path (Join-Path $PSScriptRoot 'mailroom-server/Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
$exe = Join-Path $PSScriptRoot 'mailroom-server/target/debug/mailroom-server'
if (Test-Path "$exe.exe") { $exe = "$exe.exe" }
$dir = Join-Path ([IO.Path]::GetTempPath()) ("mailroom-test-" + [guid]::NewGuid())
New-Item -ItemType Directory $dir | Out-Null
@'
bind = "127.0.0.1:8799"
database = "test.db"
[[workspace]]
slug = "acme"
hosts = ["127.0.0.1"]
domain = "acme.co.ke"
owners = ["amina@acme.co.ke"]
[[workspace]]
slug = "beta"
hosts = ["localhost"]
domain = "beta.co.ke"
owners = ["bo@beta.co.ke"]
'@ | Set-Content (Join-Path $dir 'test.toml')

$log = Join-Path $dir 'server.log'
$old = $env:MAILROOM_CONFIG
$env:MAILROOM_CONFIG = Join-Path $dir 'test.toml'
$oldDry = $env:MAIL_DRY_RUN
$env:MAIL_DRY_RUN = 'true'
$server = Start-Process $exe -WorkingDirectory $dir -RedirectStandardOutput $log -NoNewWindow -PassThru
$env:MAILROOM_CONFIG = $old
$env:MAIL_DRY_RUN = $oldDry
$acme = 'http://127.0.0.1:8799'
$beta = 'http://localhost:8799'
$script:failed = 0

function Call($method, $url, $body, $token) {
    $p = @{ Method = $method; Uri = $url; UseBasicParsing = $true }
    if ($body) { $p.Body = ($body | ConvertTo-Json); $p.ContentType = 'application/json' }
    if ($token) { $p.Headers = @{ Authorization = "Bearer $token" } }
    try { $r = Invoke-WebRequest @p; @{ status = [int]$r.StatusCode; text = "$($r.Content)" } }
    catch { if (-not $_.Exception.Response) { throw }; @{ status = [int]$_.Exception.Response.StatusCode; text = '' } }
}
function Check($name, $got, $want) {
    if ("$got" -eq "$want") { Write-Host "PASS  $name" }
    else { Write-Host "FAIL  $name (got $got, wanted $want)"; $script:failed++ }
}
function SignIn($email) {
    $r = Call POST "$acme/auth/code" @{ email = $email }
    if ($r.status -ne 200) { throw "no code for $email ($($r.status))" }
    Start-Sleep -Milliseconds 300
    $line = Get-Content $log | Select-String -SimpleMatch "for ${email}:" | Select-Object -Last 1
    $code = ($line.Line -split ' ')[-1]
    (Call POST "$acme/auth/verify" @{ email = $email; code = $code }).text
}

try {
    Start-Sleep -Seconds 1
    $priya = 'priya.shah@harborline.example'
    Check 'uninvited outsider refused' (Call POST "$acme/auth/code" @{ email = $priya }).status 403
    Check 'free mail refused' (Call POST "$acme/auth/code" @{ email = 'x@gmail.com' }).status 400

    $member = SignIn 'new@acme.co.ke'
    Check 'company address is a Member' ((Call GET "$acme/me" $null $member).text | ConvertFrom-Json).role 'Member'
    Check 'member cannot invite' (Call POST "$acme/invites" @{ email = $priya; role = 'Member' } $member).status 403

    $owner = SignIn 'amina@acme.co.ke'
    Check 'outsider cannot be Admin' (Call POST "$acme/invites" @{ email = $priya; role = 'Admin' } $owner).status 400
    Check 'owner invites outsider' (Call POST "$acme/invites" @{ email = $priya; role = 'Member' } $owner).status 200
    $guest = SignIn $priya
    Check 'invited outsider is marked external' ((Call GET "$acme/me" $null $guest).text | ConvertFrom-Json).external 'True'
    Check 'invite does not reach other workspace' (Call POST "$beta/auth/code" @{ email = $priya }).status 403
    Check 'token does not work in other workspace' (Call GET "$beta/me" $null $guest).status 401
    Check 'revoke' (Call POST "$acme/invites/revoke" @{ email = $priya } $owner).status 200
    Check 'revoked session ends' (Call GET "$acme/me" $null $guest).status 401
    Check 'revoked outsider refused' (Call POST "$acme/auth/code" @{ email = $priya }).status 403
}
finally {
    Stop-Process -Id $server.Id -Force
    Start-Sleep -Milliseconds 500
    Remove-Item $dir -Recurse -Force
}
if ($script:failed) { throw "$($script:failed) check(s) failed" }
Write-Host 'All checks passed.'
