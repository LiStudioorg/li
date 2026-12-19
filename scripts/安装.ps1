# “李”语言一键安装脚本（Windows PowerShell）
# 从 GitHub Release 下载匹配当前平台与架构的二进制，默认安装到 %USERPROFILE%\.li\bin，缓存目录为 %USERPROFILE%\.li\缓存。
[CmdletBinding()]
param(
    [string]$Version = "latest",
    [string]$Dir = "",
    [switch]$Upgrade,
    [switch]$Uninstall,
    [switch]$Help
)

$ErrorActionPreference = "Stop"
$Repo = if ($env:LI_REPO) { $env:LI_REPO } else { "LiStudioorg/li" }
$Prefix = if ($Dir) { $Dir } elseif ($env:LI_PREFIX) { $env:LI_PREFIX } else { Join-Path $env:USERPROFILE ".li" }

function Show-Usage {
    Write-Host @"
用法：安装.ps1 [参数]

参数：
  -Version <标签>   指定要安装的 Release 标签（例如 v0.1.0），默认 latest
  -Dir <路径>       安装前缀，默认 %USERPROFILE%\.li（二进制安装到 <前缀>\bin）
  -Upgrade          覆盖安装已存在的 李（与默认安装行为一致）
  -Uninstall        卸载 <前缀>\bin\李.exe 与 env.ps1（保留缓存目录）
  -Help             显示本帮助

环境变量：
  LI_PREFIX         覆盖默认安装前缀
  LI_REPO           覆盖 GitHub 仓库（默认 LiStudioorg/li）
"@
}

if ($Help) { Show-Usage; exit 0 }

if ($Uninstall) {
    $exe = Join-Path $Prefix "bin\李.exe"
    $envFile = Join-Path $Prefix "env.ps1"
    Remove-Item -Force -ErrorAction SilentlyContinue $exe, $envFile
    Write-Host "已卸载：$exe"
    Write-Host "缓存目录保留在：$(Join-Path $Prefix '缓存')（如需清理可手动删除）"
    exit 0
}

$archRaw = $env:PROCESSOR_ARCHITECTURE
if (-not $archRaw) { $archRaw = $env:PROCESSOR_ARCHITEW6432 }
$Arch = switch -Regex ($archRaw) {
    "^(AMD64|x86_64)$" { "x86_64"; break }
    "^(ARM64|aarch64)$" { "aarch64"; break }
    default { throw "不支持的架构 '$archRaw'" }
}
$Os = "windows"
$Tag = $Version
$Asset = "li-$Tag-$Os-$Arch.zip"
$Url = "https://github.com/$Repo/releases/download/$Tag/$Asset"
if ($Tag -eq "latest") {
    $Url = "https://github.com/$Repo/releases/latest/download/li-latest-$Os-$Arch.zip"
}
if ($env:LI_DOWNLOAD_URL) { $Url = $env:LI_DOWNLOAD_URL }

$Temp = Join-Path ([System.IO.Path]::GetTempPath()) ("li-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $Temp | Out-Null
try {
    $Archive = Join-Path $Temp $Asset
    Write-Host "正在下载：$Url"
    Invoke-WebRequest -Uri $Url -OutFile $Archive -UseBasicParsing
    Expand-Archive -Path $Archive -DestinationPath $Temp -Force
    $Binary = Get-ChildItem -Path $Temp -Recurse -Filter "李.exe" -File | Select-Object -First 1
    if (-not $Binary) { throw "压缩包中未找到 李.exe" }
    $BinDir = Join-Path $Prefix "bin"
    $CacheDir = Join-Path $Prefix "缓存"
    New-Item -ItemType Directory -Force -Path $BinDir, $CacheDir | Out-Null
    Copy-Item -Force $Binary.FullName (Join-Path $BinDir "李.exe")
    $EnvFile = Join-Path $Prefix "env.ps1"
    @"
# 由 scripts/安装.ps1 生成
`$env:Path = "$BinDir;" + `$env:Path
`$env:LI_CACHE_DIR = "$CacheDir"
"@ | Set-Content -Encoding UTF8 $EnvFile
    Write-Host "已安装：$BinDir\李.exe（版本：$Tag）"
    Write-Host "默认缓存目录：$CacheDir"
    Write-Host "请执行：. `"$EnvFile`" 将 李 加入 PATH 并设置缓存目录"
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $userPath -or ($userPath -notlike "*$BinDir*")) {
        Write-Host "提示：当前用户 PATH 尚未包含 $BinDir，执行 env.ps1 或重新打开终端后可用。"
    }
}
finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $Temp
}
