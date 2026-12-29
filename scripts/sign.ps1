param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Version, [Parameter(Mandatory)][string]$Key, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$hash = (Get-FileHash $Setup -Algorithm SHA256).Hash.ToLower()
$private = [Security.Cryptography.CngKey]::Import([Convert]::FromBase64String([IO.File]::ReadAllText($Key).Trim()), [Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
$ecdsa = New-Object Security.Cryptography.ECDsaCng $private
$ecdsa.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
$signature = ($ecdsa.SignData([Text.Encoding]::ASCII.GetBytes("WSR $Version $hash")) | ForEach-Object { $_.ToString('x2') }) -join ''
[IO.File]::WriteAllText($Out, "$Version`n$hash`n$signature`n")
