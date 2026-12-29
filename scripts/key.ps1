param([string]$Key = (Join-Path $HOME '.wsr\update.key'), [string]$Public = (Join-Path (Split-Path $PSScriptRoot) 'assets\update.pub'))
$ErrorActionPreference = 'Stop'
if (Test-Path $Key) { throw "The key already exists: $Key" }
$options = New-Object Security.Cryptography.CngKeyCreationParameters
$options.ExportPolicy = 'AllowPlaintextExport'
$pair = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, [NullString]::Value, $options)
New-Item -ItemType Directory -Force (Split-Path $Key) | Out-Null
[IO.File]::WriteAllText($Key, [Convert]::ToBase64String($pair.Export([Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)))
$point = $pair.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob) | Select-Object -Skip 8
[IO.File]::WriteAllText($Public, (($point | ForEach-Object { $_.ToString('x2') }) -join '') + "`n")
"Private key: $Key"
"Public key: $Public"
"Never publish the private key and keep a backup: updates cannot be signed without it."
