# The Windows half of scripts/check-trash.sh, which calls it once the test has
# given the Recycle Bin a file and a folder: they are looked for in the bin,
# and then the by-hand test is run on each kind of place without one that can
# be made here -- a network drive, a drive whose bin is turned off and one
# whose bin is smaller than the item. It makes a virtual disk and a share of
# its own in the folder -Work, both taken away at the end, and wants an
# administrator for them.
param(
    [Parameter(Mandatory)] [string] $Run,
    [Parameter(Mandatory)] [string] $Work
)
$ErrorActionPreference = "Stop"

function Check([string] $what, [string] $folder) {
    Write-Host "== $what"
    $env:CLAUSTERS_NO_TRASH = $folder
    cargo test -p clausters-gui --no-default-features --test trash_by_hand -- `
        --ignored --exact --nocapture a_disk_with_no_trash_keeps_its_files
    if ($LASTEXITCODE -ne 0) { throw "$what`: the test failed" }
}

# a name of its own: PowerShell reads `Diskpart` and `diskpart` as one, and a
# function before a program
function InDiskpart([string[]] $lines) {
    $lines | diskpart.exe
    if ($LASTEXITCODE -ne 0) { throw "diskpart: $lines" }
}

# the Recycle Bin, 10 in the shell's list of its own folders
$bin = (New-Object -ComObject Shell.Application).NameSpace(10)
$held = @($bin.Items() | Where-Object { $_.Path } | ForEach-Object { $bin.GetDetailsOf($_, 0) })
foreach ($name in "a file $Run", "a folder $Run") {
    # the shell shows a name with its extension or without it
    if (-not ($held | Where-Object { $_ -eq $name -or $_ -eq "$name.txt" })) {
        throw "the Recycle Bin does not hold '$name': $($held -join ', ')"
    }
}
Write-Host "the Recycle Bin holds both"

$free = @([char[]](71..90) | Where-Object { -not (Test-Path "${_}:\") })
$drive, $net = $free[-1], $free[-2]
$disk = Join-Path $Work "disk.vhd"
$share = "clausters-trash-$Run"
$shared = Join-Path $Work "shared"
New-Item -ItemType Directory $shared | Out-Null
$settings = $null
try {
    New-SmbShare -Name $share -Path $shared -FullAccess "$env:USERDOMAIN\$env:USERNAME" | Out-Null
    net use "${net}:" "\\localhost\$share"
    if ($LASTEXITCODE -ne 0) { throw "the share was not mounted" }
    Check "a network drive" "${net}:\"

    InDiskpart @(
        "create vdisk file=`"$disk`" maximum=200 type=expandable",
        "select vdisk file=`"$disk`"", "attach vdisk", "create partition primary",
        "format fs=ntfs quick", "assign letter=$drive"
    )
    # what the shell keeps of a drive's bin, by the volume's own name
    $volume = (Get-Volume -DriveLetter $drive).UniqueId -replace '^.*(\{.*\}).*$', '$1'
    $settings = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\$volume"
    New-Item -Force $settings | Out-Null
    New-ItemProperty -Force $settings -Name MaxCapacity -PropertyType DWord -Value 100 | Out-Null
    New-ItemProperty -Force $settings -Name NukeOnDelete -PropertyType DWord -Value 1 | Out-Null
    New-Item -ItemType Directory "${drive}:\off" | Out-Null
    Check "a drive whose Recycle Bin is turned off" "${drive}:\off"

    Set-ItemProperty $settings -Name NukeOnDelete -Value 0
    Set-ItemProperty $settings -Name MaxCapacity -Value 1
    New-Item -ItemType Directory "${drive}:\small" | Out-Null
    Check "an item larger than its Recycle Bin" "${drive}:\small"
}
finally {
    net use "${net}:" /delete /yes
    Remove-SmbShare -Name $share -Force -ErrorAction SilentlyContinue
    if (Test-Path $disk) { InDiskpart @("select vdisk file=`"$disk`"", "detach vdisk") }
    if ($settings) { Remove-Item $settings -ErrorAction SilentlyContinue }
}
