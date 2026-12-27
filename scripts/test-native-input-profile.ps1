#Requires -Version 5.1
# Inert fixtures only: no game, UI, hardware access or third-party binaries.
param([Parameter(Mandatory=$true)][string]$OutputDirectory)
$ErrorActionPreference='Stop'
Set-StrictMode -Version 3
. "$PSScriptRoot\native-input-profile.ps1"
$Work = [IO.Path]::GetFullPath($OutputDirectory)
if ([IO.Directory]::Exists($Work)) { throw 'Use a new scratch directory' }
$Uv = [Text.UTF8Encoding]::new($false)
function Plain([string]$p){
    $file=Get-Item -Force -LiteralPath $p
    if (!$file.FullName.StartsWith($Work+'\',[StringComparison]::OrdinalIgnoreCase) -or
        ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Not a fixture: $p" }
}
function Digest([string]$p){(Get-FileHash -LiteralPath $p).Hash.ToLowerInvariant()}
function Need([bool]$ok,[string]$s){if (!$ok) {throw "Fixture: $s"}}
function Seed([string]$p,[string]$s){[IO.File]::WriteAllText($p,$s,$Uv)}
function Fill {
    [void][IO.Directory]::CreateDirectory("$Native\defaults")
    Copy-Item -LiteralPath "$PSScriptRoot\native-bindings.default.ini" -Destination "$Native\defaults\bindings.ini"
    Copy-Item -LiteralPath "$PSScriptRoot\controls.ini" -Destination "$Native\defaults\controls.ini"
}
$Root = "$Work\desktop"
$Native = "$Root\native"
$Conf = $Native
$Vr = $false
$Name = 'Desktop'
Fill
Seed "$Root\controls.ini" @'
vehicle_auto_center = 1
vehicle_auto_center_delay = 2.5
aim_sensitivity = 0.42
scope_sensitivity = 1.3
smooth_steering = 120
keyboard_driving = 1
invert_y = 1
sensitivity = 0.8
horn = G
x = R, Mouse4 ; classic reload
b = X
cancel = Backspace
jump = Space
confirm = Enter
crouch = CTRL
'@
Seed "$Root\bindings.ini" @'
# A real old file can lack Horn. It should not silently become N.
Focus = T
X = J, Mouse4
LS = Shift
A = Space, Enter
Y = F
DpadRight = E, Right
Sensitivity = 0.14
'@
$before=Digest "$Root\bindings.ini"
$beforeC=Digest "$Root\controls.ini"
Initialize-KnInput
$k=Read-KnInput "$Conf\bindings.ini"
Need ($k['Horn'] -eq 'G' -and $k['VehicleAutoCenter'] -eq 'on') 'Classic driving not carried'
Need ($k['X'] -eq 'J, Mouse4' -and $k['B'] -eq 'X, Backspace' -and $k['RS'] -eq 'Ctrl, Mouse3') 'pad priority'
Need ($k['Focus'] -eq 'T' -and $k['DpadRight'] -eq 'E, Right') 'key priority'
Need ($k['Sensitivity'] -eq '0.14' -and $k['AimSensitivity'] -eq '0.0012' -and $k['InvertY'] -eq '1') 'two sensitivities'
Need ($k['SwitchShoulder'] -eq 'none' -and $k['QuickThrow'] -eq 'none') 'native key conflict'
Need ((Digest "$Conf\controls.ini") -eq $beforeC -and (Digest "$Root\bindings.ini") -eq $before) 'read-only source'
$Vr=$true
$Name='VR'
$Conf="$Native\vr-profile"
[void][IO.Directory]::CreateDirectory($Conf)
Initialize-KnInput
Need ((Digest "$Conf\bindings.ini") -eq (Digest "$Native\defaults\bindings.ini")) 'VR cross import'
$vrHash=Digest "$Conf\bindings.ini"
$Vr=$false
$Name='Desktop'
$Conf=$Native
Seed "$Conf\bindings.ini" 'Horn = F2'
Seed "$Root\controls.ini" 'horn = H'
Initialize-KnInput
Need ([IO.File]::ReadAllText("$Conf\bindings.ini") -eq 'Horn = F2' -and (Digest "$Conf\controls.ini") -eq $beforeC) 'repeated import'
Need ((Digest "$Native\vr-profile\bindings.ini") -eq $vrHash -and [IO.File]::ReadAllText("$Root\controls.ini") -eq 'horn = H') 'profile isolation'
$Root="$Work\upgrade"
$Native=$Conf="$Root\native"
Fill
# The public package used LF and UTF-8, even on a CRLF checkout.
$original=[IO.File]::ReadAllText("$Native\defaults\bindings.ini").Replace([string][char]13,'').Replace('VehicleAutoCenter = on','VehicleAutoCenter = auto')
Seed "$Conf\bindings.ini" $original
Seed "$Conf\controls.ini" ([IO.File]::ReadAllText("$Native\defaults\controls.ini").Replace([string][char]13,''))
Need ((Digest "$Conf\bindings.ini") -eq '2580dfae97ca039daa3e1f6c469021a7fb2987f5ef3376778c69612eebfc0ab2') 'old immutable template'
Seed "$Root\bindings.ini" 'Focus = F5'
Seed "$Root\controls.ini" "horn = Mouse5"
Initialize-KnInput
$k=Read-KnInput "$Conf\bindings.ini"
Need ($k['Focus'] -eq 'F5' -and $k['Horn'] -eq 'Mouse5') 'upgrade from first 0.40'
Need ([IO.File]::ReadAllText("$Conf\bindings.ini.before-kbm") -ceq $original) 'recoverable previous keys'
Need (Test-Path -LiteralPath "$Conf\controls.ini.before-kbm") 'recoverable previous controls'
$Root="$Work\custom"
$Native=$Conf="$Root\native"
Fill
Seed "$Conf\bindings.ini" 'X = F4'
Seed "$Conf\controls.ini" 'aim_sensitivity = 0.48'
Seed "$Root\bindings.ini" 'X = R, Mouse4'
Initialize-KnInput
Need ([IO.File]::ReadAllText("$Conf\bindings.ini") -eq 'X = F4' -and [IO.File]::ReadAllText("$Conf\controls.ini") -eq 'aim_sensitivity = 0.48') 'changed Native settings'
$Root="$Work\aliases"
$Native=$Conf="$Root\native"
Fill
Seed "$Root\controls.ini" @'
pause = F2
map = M
interact = J
shoot_key = L
aim_key = H
flight_pitch_down = Shift
flight_pitch_up = Ctrl
flight_roll_left = A
radio = Z
phone = F3
action = X
reload = R
'@
Seed "$Root\bindings.ini" @'
FlightPitchUp = Num2
flight_pitch_down = Num8
FlightGear = U
FlightYawRight = E
FlightThrottleUp = W
flight_throttle_down = S
FlightRollLeft = Q
flight_roll_right = D
flight_fire = Space
RadioWheel = K
Phone = F2
DpadUp = Up
'@
$inputs = @(Digest "$Root\controls.ini"; Digest "$Root\bindings.ini")
Initialize-KnInput
$k=Read-KnInput "$Conf\bindings.ini"
$c=Read-KnInput "$Conf\controls.ini"
Need ($k['AircraftPitchForward'] -eq 'Num8' -and $k['AircraftPitchBack'] -eq 'Num2') 'aircraft pitch direction'
Need ($k['AircraftGear'] -eq 'U' -and $k['AircraftYawRight'] -eq 'E') 'aircraft aliases'
Need ($c['flight_throttle_up'] -eq 'W' -and $c['flight_throttle_down'] -eq 'S' -and $c['flight_fire'] -eq 'Space') 'pilot actions'
Need ($c['flight_roll_left'] -eq 'Q' -and $c['flight_roll_right'] -eq 'D' -and $c['radio_wheel'] -eq 'K') 'pilot action priority'
Need ($k['DpadUp'] -eq 'Up, F2' -and $k['DpadRight'] -eq 'Right, J' -and $k['Menu'] -eq 'Esc, F2, M') 'phone, interaction and menu'
Need ($k['LT'] -eq 'Mouse2, H' -and $k['RT'] -eq 'Mouse1, L') 'keyboard and mouse triggers'
Need ($k['X'] -eq 'X' -and $k['B'] -eq 'R, Backspace') 'old action and reload aliases'
Need ((Digest "$Root\controls.ini") -eq $inputs[0] -and (Digest "$Root\bindings.ini") -eq $inputs[1]) 'old files untouched'
$Root="$Work\fresh"
$Native=$Conf="$Root\native"
Fill
Initialize-KnInput
Need ((Digest "$Conf\bindings.ini") -eq (Digest "$Native\defaults\bindings.ini")) 'new install'
Need (!(Test-Path -LiteralPath "$Root\controls.ini") -and !(Test-Path -LiteralPath "$Root\bindings.ini")) 'no Classic write'
Write-Host 'PASS: Classic to Native import, existing profile, backup, one-shot, VR isolation and defaults.'
