# Kestrel-Next portable profile migration. Windows PowerShell 5.1.
# Called by the Native launcher after it has locked this installation.
# Never write into the Classic profile. Only replace known, untouched
# first-release defaults, and keep the old bytes beside every replacement.

function Read-KnInput([string]$Path) {
    $pairs = [ordered]@{}
    if (!(Test-Path -LiteralPath $Path)) { return $pairs }
    Plain $Path
    if ((Get-Item -Force -LiteralPath $Path).Length -gt 1MB) { throw "Unexpected input file size: $Path" }
    $content = [IO.File]::ReadAllText($Path)
    foreach ($line in ($content -split '\r?\n')) {
        $row = ($line -split '[;#]',2)[0].Trim()
        if ($row -match '^([a-zA-Z0-9_]+)\s*=\s*(\S.*)$') { $pairs[$Matches[1]] = $Matches[2].Trim() }
    }
    return $pairs
}

function Join-KnKeys([string[]]$Values) {
    $list = @((($Values -join ',') -split ',') | ForEach-Object { $_.Trim() } |
        Where-Object { $_ -match '^[A-Za-z0-9_]+$' -and $_ -notin 'off','none','unbound' } |
        Select-Object -Unique)
    if (!$list.Count) { return 'none' }
    return ($list -join ', ')
}

# Native reads these actions only from controls.ini. Copy any explicit
# Classic bindings there once, without changing either of the source files.
function Get-KnActionOverrides([string]$Saved,[string]$Controls) {
    $old = Read-KnInput $Saved
    $ctl = Read-KnInput $Controls
    foreach ($name in 'radio_wheel','flight_roll_left','flight_roll_right',
             'flight_throttle_up','flight_throttle_down','flight_fire') {
        $alias = $name.Replace('_','')
        $value = if ($old[$name]) { $old[$name] } elseif ($old[$alias]) { $old[$alias] }
            elseif ($ctl[$name]) { $ctl[$name] } elseif ($ctl[$alias]) { $ctl[$alias] }
            elseif ($name -eq 'radio_wheel') { $ctl['radio'] }
        if ($value -and $value -ne $ctl[$name] -and $value -match '^[A-Za-z0-9_]+(?:\s*,\s*[A-Za-z0-9_]+)*$') {
            "$name = $value"
        }
    }
}

function New-KnBindings([string]$Defaults,[string]$Saved,[string]$Controls) {
    $keys = Read-KnInput $Defaults
    $old = Read-KnInput $Saved
    $ctl = Read-KnInput $Controls
    if (!$old.Count -and !$ctl.Count) { return [IO.File]::ReadAllText($Defaults) }
    # controls.ini uses action names, bindings.ini uses controller buttons.
    # Explicit controller assignments win, just as in the Classic poller.
    $table = [ordered]@{
        move_up='MoveUp'; move_down='MoveDown'; move_left='MoveLeft'; move_right='MoveRight'
        look_up='LookUp'; look_down='LookDown'; look_left='LookLeft'; look_right='LookRight'
        dpad_up='DpadUp'; dpad_down='DpadDown'; dpad_left='DpadLeft'; dpad_right='DpadRight'
        sprint='LS'; crouch='RS'; cover='RB'; weapon_wheel='LB'; enter_vehicle='Y'
        view='View'; menu='Menu'; focus='Focus'; horn='Horn'; headlights='Headlights'
        handbrake='Handbrake'; right_stick_mouse='RightStickMouse'; action='X'; reload='B'
        flight_yaw_left='AircraftYawLeft'; flight_yaw_right='AircraftYawRight'
        flight_pitch_down='AircraftPitchForward'; flight_pitch_up='AircraftPitchBack'; flight_gear='AircraftGear'
        a='A'; b='B'; x='X'; y='Y'; lb='LB'; rb='RB'; ls='LS'; rs='RS'; lt='LT'; rt='RT'
    }
    # Don't let a malformed line in an unrelated INI become a new setting.
    $validKeys = '^(?:[A-Za-z0-9_]+)(?:\s*,\s*[A-Za-z0-9_]+)*$'
    foreach ($k in $table.Keys) {
        $value = if ($ctl[$k]) { $ctl[$k] } else { $ctl[$k.Replace('_','')] }
        if ($value -and $value -match $validKeys) {
            $keys[$table[$k]] = $value
        }
    }
    foreach ($item in @(@('A','jump','confirm'),@('B','reload','cancel'))) {
        $dest = $item[0]
        if (!$ctl[$dest] -and !$ctl[$item[1]] -and !$ctl[$item[2]]) { continue }
        $first = if ($ctl[$dest]) { $ctl[$dest] } elseif ($ctl[$item[1]]) { $ctl[$item[1]] } else { ($keys[$dest] -split ',')[0] }
        $second = if ($ctl[$item[2]]) { $ctl[$item[2]] } elseif ($dest -eq 'A') { 'Enter' } else { 'Backspace' }
        $keys[$dest] = Join-KnKeys @($first,$second)
    }
    $keys['Menu'] = Join-KnKeys @($keys['Menu'],$ctl['pause'],$ctl['map'])
    $keys['DpadRight'] = Join-KnKeys @($keys['DpadRight'],$ctl['interact'])
    $keys['X'] = Join-KnKeys @($keys['X'],$ctl['melee'])
    if (!$ctl['lt']) { $keys['LT'] = Join-KnKeys @($keys['LT'],$ctl['aim_key']) }
    if (!$ctl['rt']) { $keys['RT'] = Join-KnKeys @($keys['RT'],$ctl['shoot_key']) }
    if ($ctl['crouch'] -eq 'Ctrl' -and !$ctl['rs']) { $keys['RS'] = 'Ctrl, Mouse3' }
    foreach ($switch in @('invert_y','keyboard_driving')) {
        $key = if ($switch -eq 'invert_y') { 'InvertY' } else { 'KeyboardDriving' }
        if ($ctl[$switch] -in 'on','true','1','yes') { $keys[$key]='1' }
        if ($ctl[$switch] -in 'off','false','0','no') { $keys[$key]='0' }
    }
    if ($ctl['vehicle_auto_center'] -in 'on','1','true','yes') { $keys['VehicleAutoCenter']='on' }
    if ($ctl['vehicle_auto_center'] -in 'off','0','false','no') { $keys['VehicleAutoCenter']='off' }
    if ($ctl['vehicle_auto_center'] -in 'auto','delay','pc') { $keys['VehicleAutoCenter']='auto' }
    $culture=[Globalization.CultureInfo]::InvariantCulture
    $number=0.0
    if ([double]::TryParse([string]$ctl['sensitivity'],[Globalization.NumberStyles]::Float,$culture,[ref]$number) -and
        $number -gt 0 -and $number -le 100) {
        $keys['AimSensitivity'] = [Math]::Max(0.00005, [Math]::Min(0.05, (0.0015*$number))).ToString('0.########',$culture)
    }
    foreach ($k in $old.Keys) {
        $dest = switch ($k.Replace('_','')) {
            'flightyawleft' {'AircraftYawLeft'}
            'flightyawright' {'AircraftYawRight'}
            'flightgear' {'AircraftGear'}
            'flightpitchdown' {'AircraftPitchForward'}
            'flightpitchup' {'AircraftPitchBack'}
            default { $k }
        }
        if (!$keys.Contains($dest)) { continue }
        $value = $old[$k]
        if ($dest -in 'Sensitivity','AimSensitivity') {
            if (![double]::TryParse($value,[Globalization.NumberStyles]::Float,$culture,[ref]$number) -or
                !($number -gt 0 -and $number -le 100)) { continue }
        } elseif ($value -notmatch $validKeys) { continue }
        $keys[$dest] = $value
    }
    $phone = if ($old['phone']) { $old['phone'] } else { $ctl['phone'] }
    if ($phone -and $phone -match $validKeys) { $keys['DpadUp'] = Join-KnKeys @($keys['DpadUp'],$phone) }
    # Classic kept vehicle keys in controls.ini. Unspecified Darner
    # actions must not steal G (horn) or X (back) while aiming.
    $lines = @('# Kestrel-Next | Native desktop controls | edited in F10')
    foreach ($key in $keys.Keys) { $lines += "$key = $($keys[$key])" }
    return ($lines -join [Environment]::NewLine) + [Environment]::NewLine
}

function Write-KnSeed([string]$Path,[byte[]]$Content,[string]$Expected) {
    $previous = $Path + '.before-kbm'
    if ($Expected -and (Test-Path -LiteralPath $previous)) {
        Plain $previous
        if ((Digest $previous) -ne $Expected) { throw "A different controls backup exists: $previous" }
        $previous += '-' + [Guid]::NewGuid().ToString('N')
    }
    $tmpfile = $Path + '.seed-' + [Guid]::NewGuid().ToString('N')
    [IO.File]::WriteAllBytes($tmpfile,$Content)
    Plain $tmpfile
    if ($Expected) {
        Plain $Path
        if ((Digest $Path) -ne $Expected) { throw 'Input settings changed during import; retry with the game closed.' }
        [IO.File]::Replace($tmpfile,$Path,$previous,$true)
        if ((Digest $previous) -ne $Expected) { throw "Check input backup: $previous" }
    } else { [IO.File]::Move($tmpfile,$Path) }
}

function Initialize-KnInput {
    $firstDefaults = @{
        'bindings.ini' = '2580dfae97ca039daa3e1f6c469021a7fb2987f5ef3376778c69612eebfc0ab2'
        'controls.ini' = '3ed732447c15a375f78d4fbc4b277091f7ba669bb6c33037423fcab1e3ef8088'
    }
    $record = "$Conf\.kn-keyboard-v1"
    $already = Test-Path -LiteralPath $record
    if ($already) { Plain $record }
    $ctl = "$Conf\controls.ini"
    $keys = "$Conf\bindings.ini"
    $template = "$Native\defaults\bindings.ini"
    foreach ($item in @('controls.ini','bindings.ini')) {
        $p = Join-Path $Conf $item
        $replace = ''
        if (Test-Path -LiteralPath $p) {
            Plain $p
            if ($Vr -or $already) { continue }
            if ((Digest $p) -cne $firstDefaults[$item]) { continue }
            $replace = $firstDefaults[$item]
        }
        if ($Vr -or $already) {
            $content = [IO.File]::ReadAllBytes("$Native\defaults\$item")
        } elseif ($item -eq 'controls.ini') {
            $source = if (Test-Path -LiteralPath "$Root\controls.ini") { "$Root\controls.ini" } else { "$Native\defaults\controls.ini" }
            Plain $source
            if ((Get-Item -LiteralPath $source).Length -gt 1MB) { throw 'Unexpected controls.ini size.' }
            $extra = @(Get-KnActionOverrides "$Root\bindings.ini" $source)
            if ($extra.Count) {
                $nl = [Environment]::NewLine
                $content = $Uv.GetBytes([IO.File]::ReadAllText($source) + $nl + ($extra -join $nl) + $nl)
            } else {
                if ($replace -and (Digest $source) -eq $replace) { continue }
                $content = [IO.File]::ReadAllBytes($source)
            }
        } elseif (!(Test-Path -LiteralPath "$Root\bindings.ini") -and
                  (Digest $ctl) -eq (Digest "$Native\defaults\controls.ini")) {
            $content = [IO.File]::ReadAllBytes($template)
        } else {
            $content = $Uv.GetBytes((New-KnBindings $template "$Root\bindings.ini" $ctl))
        }
        Write-KnSeed $p $content $replace
    }
    if (!$already) {
        Write-KnSeed $record ($Uv.GetBytes('Kestrel keyboard profile v1')) ''
        Write-Host "  $Name input: defaults installed where needed. Existing custom files kept."
    }
    Plain $keys
    Plain $ctl
}
