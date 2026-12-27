# Kestrel-Next Automated In-World 3D Benchmark & A/B Regression Harness
# Supports:
#   1) Offline / Post-Run Log Analysis (-AnalyzeLog <path> [-BaselineLog <path>])
#   2) Live 60s In-World 3D Capture (auto-attaches to running kestrel-next or launches start-kestrel-next.ps1 -ProfileCpu)

[CmdletBinding()]
param(
    [string]$AnalyzeLog = '',
    [string]$BaselineLog = '',
    [string]$Label = '',
    [string]$BaselineLabel = 'Baseline',

    [int]$MinDraws = 1000,
    [int]$SkipWarmupIntervals = 2,
    [int]$WindowIntervals = 0,
    [switch]$FromEnd,

    [int]$DurationSec = 60,
    [int]$TimeoutSec = 600,
    [switch]$AttachRunning,
    [switch]$ForceNewLaunch,
    [switch]$AutoClose,

    [string]$GameDir = '',
    [string]$RuntimeRoot = '',
    [ValidateSet('', 'series-s', 'series-x')]
    [string]$Console = '',
    [ValidateSet('', '0', '1')]
    [string]$FastList = '',
    [ValidateSet('', '0', '1')]
    [string]$BarrierCoalesce = '',
    [switch]$NoProfileCpu,
    [switch]$ProfileGpu,

    [string]$OutMarkdown = '',
    [switch]$SaveReport,
    [switch]$NoSaveReport
)

$ErrorActionPreference = 'Stop'
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
} catch {}

$Inv = [System.Globalization.CultureInfo]::InvariantCulture

function ConvertTo-DoubleInvariant {
    param([string]$Text, [double]$Default = 0.0)
    if ([string]::IsNullOrWhiteSpace($Text)) {
        return $Default
    }
    $parsed = 0.0
    if ([double]::TryParse($Text.Trim(), [System.Globalization.NumberStyles]::Float, $Inv, [ref]$parsed)) {
        return $parsed
    }
    return $Default
}

function Strip-Ansi {
    param([string]$Line)
    if ($null -eq $Line) { return '' }
    return ($Line -replace '\x1b\[[0-9;]*[A-Za-z]', '')
}

function Get-Percentile {
    param([double[]]$SortedValues, [double]$Percentile)
    if (-not $SortedValues -or $SortedValues.Count -eq 0) {
        return 0.0
    }
    if ($SortedValues.Count -eq 1) {
        return $SortedValues[0]
    }
    $p = [Math]::Max(0.0, [Math]::Min(100.0, $Percentile)) / 100.0
    $idx = $p * ($SortedValues.Count - 1)
    $lo = [int][Math]::Floor($idx)
    $hi = [int][Math]::Ceiling($idx)
    if ($lo -eq $hi) {
        return $SortedValues[$lo]
    }
    $frac = $idx - $lo
    return ($SortedValues[$lo] * (1.0 - $frac)) + ($SortedValues[$hi] * $frac)
}

function Get-Average {
    param([double[]]$Values)
    if (-not $Values -or $Values.Count -eq 0) {
        return 0.0
    }
    $sum = 0.0
    foreach ($v in $Values) {
        $sum += $v
    }
    return ($sum / $Values.Count)
}

function Resolve-KestrelRuntimeRoot {
    param([string]$ExplicitRoot)
    if ($ExplicitRoot -and (Test-Path -LiteralPath $ExplicitRoot)) {
        return (Resolve-Path -LiteralPath $ExplicitRoot).Path
    }

    # 1) Check if kestrel-next is currently running and derive root from <root>\bin\kestrel-next.exe
    $running = @(Get-Process -Name 'kestrel-next' -ErrorAction SilentlyContinue)
    foreach ($p in $running) {
        try {
            if ($p.Path) {
                $binParent = Split-Path -Parent $p.Path
                if ((Split-Path -Leaf $binParent) -ieq 'bin') {
                    $cand = Split-Path -Parent $binParent
                    if (Test-Path -LiteralPath $cand) {
                        return $cand
                    }
                }
            }
        } catch {}
    }

    # 2) Portable root next to script or parent of scripts\
    $here = $PSScriptRoot
    if (Test-Path -LiteralPath (Join-Path $here 'bin\kestrel-next.exe')) {
        return $here
    }
    if ((Split-Path -Leaf $here) -ieq 'scripts') {
        $parent = Split-Path -Parent $here
        if (Test-Path -LiteralPath (Join-Path $parent 'bin\kestrel-next.exe')) {
            return $parent
        }
        $outer = Split-Path -Parent $parent
        if ($outer) {
            $siblingPlay = Join-Path $outer 'kestrel-next-play'
            if (Test-Path -LiteralPath (Join-Path $siblingPlay 'bin\kestrel-next.exe')) {
                return $siblingPlay
            }
        }
        return $parent
    }
    return $here
}

# Regex definitions supporting both classic logs and v0.13.0+ recording & module CPU split logs
$Script:RxTimestamp = '^(?<ts>\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?)'
$Script:RxAdapter   = 'selected high-performance adapter\s+adapter=(?<adapter>.+?)\s+vendor=0x[0-9a-fA-F]+\s+vram_mb=(?<vram>\d+)'
$Script:RxDisplay   = 'display: the mode reported to the title\s+width=(?<w>\d+)\s+height=(?<h>\d+)'
$Script:RxRecomp    = 'kn-recomp: surgical hot-function detours applied\s+replaced=(?<rep>\d+).*?simd="(?<simd>[^"]+)"'
$Script:RxFastList  = '(?:KN_FAST_LIST|fast[-_ ]list)(?:=|[^\r\n]*?\b(?:on|enabled|mode)=)(?<fl>true|false|\d+)'

$Script:RxPacing = 'times between presents over (?<p_frames>\d+) frames:\s+shortest (?<p_min>\d+(?:\.\d+)?) ms,\s+median (?<p_med>\d+(?:\.\d+)?),\s+95th percentile (?<p_95>\d+(?:\.\d+)?),\s+99th (?<p_99>\d+(?:\.\d+)?),\s+longest (?<p_max>\d+(?:\.\d+)?)'

$Script:RxFps = '(?<fps>\d+(?:\.\d+)?)\s+fps,\s+(?<ms>\d+(?:\.\d+)?)\s+ms/frame\s+\((?:(?<rec>\d+(?:\.\d+)?)\s+ms\s+recording(?:\s*[\[\(](?<calls>\d+(?:\.\d+)?)(?<calls_unit>[kKmM])?(?:\s*calls)?[^\]\)]*[\]\)])?\s*[;,]\s*)?(?<prep>\d+(?:\.\d+)?)\s+ms\s+preparing:\s+copies\s+(?<copy_ms>\d+(?:\.\d+)?)\s+ms\s+(?<copy_mb>\d+(?:\.\d+)?)\s+MB;\s+(?<gpu>\d+(?:\.\d+)?)\s+ms\s+on\s+the\s+GPU(?:;\s+(?<pres_wait>\d+(?:\.\d+)?)\s+ms\s+presenting)?(?:;\s+(?<back_ms>\d+(?:\.\d+)?)\s+ms\s+copying\s+back\s+(?<back_mb>\d+(?:\.\d+)?)\s+MB)?[^\)]*\),\s+(?<draws>\d+(?:\.\d+)?)\s+draws/frame(?:;\s+dropped\s+per\s+frame:\s+(?<dropped>\d+(?:\.\d+)?)\s+without\s+a\s+host\s+pipeline\s+\((?<making>\d+)\s+being\s+made\))?'

$Script:RxSubmitZonesPresent = 'submit path per frame[^:]*:.*?\bthe title''s present\s+(?<sz_pres>\d+(?:\.\d+)?)\s+ms'
$Script:RxBarriersCoalesce   = 'barriers \(KN_OPT_BARRIER_COALESCE\) per frame:\s+(?<b_raw>\d+(?:\.\d+)?)\s+->\s+(?<b_emit>\d+(?:\.\d+)?)\s+global barriers\s+\(-(?<b_pct>\d+(?:\.\d+)?)% stalls:\s+(?<b_rar>\d+(?:\.\d+)?)\s+RAR elided,\s+(?<b_sb>\d+(?:\.\d+)?)\s+split-begin elided,\s+(?<b_mrg>\d+(?:\.\d+)?)\s+merged/deduped,\s+(?<b_emp>\d+(?:\.\d+)?)\s+empty Barrier calls skipped\)'
$Script:RxBinders = 'threads that bind draws:\s+(?<binders>\d+),\s+(?<bind_pct>\d+(?:\.\d+)?)%\s+together(?:\s+\((?<bind_sched_ms>\d+(?:\.\d+)?)\s+ms/frame\s+scheduled\s+CPU\))?'

$Script:RxSplitDrawBinders = 'draw-binders(?:\s*\((?<db_meta>[^\)]*)\))?:\s*title\s+(?<db_title>\d+(?:\.\d+)?)%\s*\|\s*kestrel[-_]next(?:\.exe)?\s+(?<db_kn>\d+(?:\.\d+)?)%\s*\|\s*d3d(?:12)?\+(?:drv|driver)\s+(?<db_d3d>\d+(?:\.\d+)?)%\s*\|\s*os\s+(?<db_os>\d+(?:\.\d+)?)%'
$Script:RxSplitOtherBusy   = 'other-busy(?:\s*\((?<ob_meta>[^\)]*)\))?:\s*title\s+(?<ob_title>\d+(?:\.\d+)?)%\s*\|\s*kestrel[-_]next(?:\.exe)?\s+(?<ob_kn>\d+(?:\.\d+)?)%\s*\|\s*d3d(?:12)?\+(?:drv|driver)\s+(?<ob_d3d>\d+(?:\.\d+)?)%\s*\|\s*os\s+(?<ob_os>\d+(?:\.\d+)?)%'
$Script:RxClassicSamples   = 'samples of (?<tname>.+?) #(?<tid>\d+) \((?<scount>\d+) samples\):\s*(?<mods>.+)$'

$Script:RxShadowMem  = 'memory:\s+process\s+(?<proc_mb>\d+(?:\.\d+)?)\s+MB\s+private and resident;\s+host copies of title memory\s+(?<copies_n>\d+)\s+alive\s+(?<copies_mb>\d+(?:\.\d+)?)\s+MB'
$Script:RxWorkingSet = 'working set[:\s]+(?<ws_mb>\d+(?:\.\d+)?)\s+MB'
$Script:RxCardCopies = 'host copies in the card''s memory:\s+(?<card_copies_n>\d+)\s+copies\s+(?<card_copies_mb>\d+(?:\.\d+)?)\s+MB'
$Script:RxHostMem    = 'the layer''s memory on the host device,\s+MB[^:]*:\s+on the card\s+(?<layer_card_mb>\d+(?:\.\d+)?):.*?in the PC''s memory\s+(?<layer_pc_mb>\d+(?:\.\d+)?):'
$Script:RxCardBudget = 'the card''s own memory in use\s+(?<vram_used_mb>\d+(?:\.\d+)?)\s+of a budget of\s+(?<vram_budget_mb>\d+(?:\.\d+)?)'

function New-ParserState {
    param([string]$SourcePath)
    return [pscustomobject]@{
        SourcePath      = $SourcePath
        Adapter         = ''
        AdapterVramMb   = 0
        Resolution      = ''
        Recomp          = ''
        FastList        = ''
        Intervals       = [System.Collections.Generic.List[object]]::new()
        PendingPacing   = $null
        LastInterval    = $null
        ProcessRamMb    = [System.Collections.Generic.List[double]]::new()
        WorkingSetMb    = [System.Collections.Generic.List[double]]::new()
        HostCopiesMb    = [System.Collections.Generic.List[double]]::new()
        HostCopiesCount = [System.Collections.Generic.List[double]]::new()
        CardCopiesMb    = [System.Collections.Generic.List[double]]::new()
        LayerCardMb     = [System.Collections.Generic.List[double]]::new()
        VramUsedMb      = [System.Collections.Generic.List[double]]::new()
        VramBudgetMb    = 0.0
    }
}

function Step-ParserLine {
    param(
        [Parameter(Mandatory = $true)]$State,
        [AllowEmptyString()][string]$RawLine
    )
    if ([string]::IsNullOrWhiteSpace($RawLine)) {
        return $null
    }
    $line = (Strip-Ansi $RawLine).Trim()
    if (-not $line) {
        return $null
    }

    if (-not $State.Adapter -and $line -match $Script:RxAdapter) {
        $State.Adapter       = $Matches['adapter'].Trim()
        $State.AdapterVramMb = [int](ConvertTo-DoubleInvariant $Matches['vram'])
    }
    if (-not $State.Resolution -and $line -match $Script:RxDisplay) {
        $State.Resolution = "$($Matches['w'])x$($Matches['h'])"
    }
    if (-not $State.Recomp -and $line -match $Script:RxRecomp) {
        $State.Recomp = "$($Matches['rep']) detours ($($Matches['simd']))"
    }
    if (-not $State.FastList -and $line -match $Script:RxFastList) {
        $State.FastList = $Matches['fl']
    }

    if ($line -match $Script:RxPacing) {
        $State.PendingPacing = [pscustomobject]@{
            Frames = [int](ConvertTo-DoubleInvariant $Matches['p_frames'])
            MinMs  = ConvertTo-DoubleInvariant $Matches['p_min']
            MedMs  = ConvertTo-DoubleInvariant $Matches['p_med']
            P95Ms  = ConvertTo-DoubleInvariant $Matches['p_95']
            P99Ms  = ConvertTo-DoubleInvariant $Matches['p_99']
            MaxMs  = ConvertTo-DoubleInvariant $Matches['p_max']
        }
        return $null
    }

    if ($line -match $Script:RxFps) {
        $ts = ''
        if ($line -match $Script:RxTimestamp) {
            $ts = $Matches['ts']
        }
        $null = ($line -match $Script:RxFps)
        $fps     = ConvertTo-DoubleInvariant $Matches['fps']
        $ms      = ConvertTo-DoubleInvariant $Matches['ms']
        $hasRec  = -not [string]::IsNullOrEmpty($Matches['rec'])
        $recMs   = if ($hasRec) { ConvertTo-DoubleInvariant $Matches['rec'] } else { $null }
        $callsK  = $null
        if (-not [string]::IsNullOrEmpty($Matches['calls'])) {
            $rawCalls = ConvertTo-DoubleInvariant $Matches['calls']
            $unit     = if ($Matches['calls_unit']) { $Matches['calls_unit'].ToLowerInvariant() } else { '' }
            $callsK   = if ($unit -eq 'k') { $rawCalls } elseif ($unit -eq 'm') { $rawCalls * 1000.0 } else { $rawCalls / 1000.0 }
        }
        $prepMs  = ConvertTo-DoubleInvariant $Matches['prep']
        $copyMs  = ConvertTo-DoubleInvariant $Matches['copy_ms']
        $copyMb  = ConvertTo-DoubleInvariant $Matches['copy_mb']
        $gpuMs   = ConvertTo-DoubleInvariant $Matches['gpu']
        $hasPres = -not [string]::IsNullOrEmpty($Matches['pres_wait'])
        $presMs  = if ($hasPres) { ConvertTo-DoubleInvariant $Matches['pres_wait'] } else { $null }
        $backMs  = ConvertTo-DoubleInvariant $Matches['back_ms']
        $backMb  = ConvertTo-DoubleInvariant $Matches['back_mb']
        $draws   = ConvertTo-DoubleInvariant $Matches['draws']
        $dropped = ConvertTo-DoubleInvariant $Matches['dropped']

        $presVal         = if ($hasPres) { [double]$presMs } else { 0.0 }
        $nonPresentWall  = [Math]::Max(0.0, $ms - $presVal)
        $nonSubmitWallMs = [Math]::Max(0.0, $ms - $prepMs - $gpuMs - $backMs)
        $engineWallMs    = [Math]::Max(0.0, $ms - $presVal - $prepMs - $gpuMs - $backMs)

        $iv = [pscustomobject]@{
            Index            = $State.Intervals.Count
            Timestamp        = $ts
            Fps              = $fps
            Ms               = $ms
            HasRec           = $hasRec
            RecMs            = $recMs
            CallsK           = $callsK
            PrepMs           = $prepMs
            CopyMs           = $copyMs
            CopyMb           = $copyMb
            GpuMs            = $gpuMs
            HasPresentWait   = $hasPres
            PresentWaitMs    = $presMs
            BackMs           = $backMs
            BackMb           = $backMb
            NonPresentWallMs = $nonPresentWall
            EngineWallMs     = $engineWallMs
            NonSubmitWallMs  = $nonSubmitWallMs
            Draws            = $draws
            Dropped          = $dropped
            Pacing           = $State.PendingPacing
            BinderThreads    = $null
            BinderCpuPct     = $null
            BinderSchedMs    = $null
            HasBarriers      = $false
            BarriersRaw      = $null
            BarriersEmit     = $null
            BarriersEmptySk  = $null
            HasDrawSplit    = $false
            DbTitlePct      = 0.0
            DbKnPct         = 0.0
            DbD3dPct        = 0.0
            DbOsPct         = 0.0
            HasOtherSplit   = $false
            ObTitlePct      = 0.0
            ObKnPct         = 0.0
            ObD3dPct        = 0.0
            ObOsPct         = 0.0
            SplitIsV13      = $false
        }
        $State.PendingPacing = $null
        $State.Intervals.Add($iv)
        $State.LastInterval = $iv
        return $iv
    }

    if ($null -ne $State.LastInterval) {
        if (-not $State.LastInterval.HasPresentWait -and $line -match $Script:RxSubmitZonesPresent) {
            $szPres = ConvertTo-DoubleInvariant $Matches['sz_pres']
            $State.LastInterval.HasPresentWait   = $true
            $State.LastInterval.PresentWaitMs    = $szPres
            $State.LastInterval.NonPresentWallMs = [Math]::Max(0.0, $State.LastInterval.Ms - $szPres)
            $State.LastInterval.EngineWallMs     = [Math]::Max(0.0, $State.LastInterval.Ms - $szPres - $State.LastInterval.PrepMs - $State.LastInterval.GpuMs - $State.LastInterval.BackMs)
            return $null
        }

        if ($line -match $Script:RxBarriersCoalesce) {
            $State.LastInterval.HasBarriers     = $true
            $State.LastInterval.BarriersRaw     = ConvertTo-DoubleInvariant $Matches['b_raw']
            $State.LastInterval.BarriersEmit    = ConvertTo-DoubleInvariant $Matches['b_emit']
            $State.LastInterval.BarriersEmptySk = ConvertTo-DoubleInvariant $Matches['b_emp']
            return $null
        }

        if ($line -match $Script:RxBinders) {
            $State.LastInterval.BinderThreads = [int](ConvertTo-DoubleInvariant $Matches['binders'])
            $State.LastInterval.BinderCpuPct  = ConvertTo-DoubleInvariant $Matches['bind_pct']
            if (-not [string]::IsNullOrEmpty($Matches['bind_sched_ms'])) {
                $State.LastInterval.BinderSchedMs = ConvertTo-DoubleInvariant $Matches['bind_sched_ms']
            }
            return $null
        }

        if ($line -match 'module CPU split') {
            $State.LastInterval.SplitIsV13 = $true
            if ($line -match $Script:RxSplitDrawBinders) {
                $dbMeta = if ($Matches['db_meta']) { $Matches['db_meta'] } else { '' }
                $dbt = ConvertTo-DoubleInvariant $Matches['db_title']
                $dbk = ConvertTo-DoubleInvariant $Matches['db_kn']
                $dbd = ConvertTo-DoubleInvariant $Matches['db_d3d']
                $dbo = ConvertTo-DoubleInvariant $Matches['db_os']
                if ($dbMeta -notmatch '^\s*0\s+samples\b' -and (($dbt + $dbk + $dbd + $dbo) -gt 0.0)) {
                    $State.LastInterval.HasDrawSplit = $true
                    $State.LastInterval.DbTitlePct   = $dbt
                    $State.LastInterval.DbKnPct      = $dbk
                    $State.LastInterval.DbD3dPct     = $dbd
                    $State.LastInterval.DbOsPct      = $dbo
                } else {
                    $State.LastInterval.HasDrawSplit = $false
                }
            }
            if ($line -match $Script:RxSplitOtherBusy) {
                $obMeta = if ($Matches['ob_meta']) { $Matches['ob_meta'] } else { '' }
                $obt = ConvertTo-DoubleInvariant $Matches['ob_title']
                $obk = ConvertTo-DoubleInvariant $Matches['ob_kn']
                $obd = ConvertTo-DoubleInvariant $Matches['ob_d3d']
                $obo = ConvertTo-DoubleInvariant $Matches['ob_os']
                if ($obMeta -notmatch '^\s*0\s+samples\b' -and (($obt + $obk + $obd + $obo) -gt 0.0)) {
                    $State.LastInterval.HasOtherSplit = $true
                    $State.LastInterval.ObTitlePct    = $obt
                    $State.LastInterval.ObKnPct       = $obk
                    $State.LastInterval.ObD3dPct      = $obd
                    $State.LastInterval.ObOsPct       = $obo
                } else {
                    $State.LastInterval.HasOtherSplit = $false
                }
            }
            return $null
        }

        if (-not $State.LastInterval.SplitIsV13 -and $line -match $Script:RxClassicSamples) {
            $tname = $Matches['tname']
            $mods  = $Matches['mods']
            $tPct = 0.0; $knPct = 0.0; $d3dPct = 0.0; $osPct = 0.0
            foreach ($part in ($mods -split ',\s*')) {
                if ($part -match '^(?<m>.+?)\s+(?<p>\d+(?:\.\d+)?)%$') {
                    $mName = $Matches['m'].Trim().ToLowerInvariant()
                    $pVal  = ConvertTo-DoubleInvariant $Matches['p']
                    if ($mName -match 'no host module|title|^kn-image-') {
                        $tPct += $pVal
                    } elseif ($mName -match 'kestrel-next|the layer') {
                        $knPct += $pVal
                    } elseif ($mName -match 'd3d12|dxgi|amdxc|atidxx|nvwgf|nvldd|igd|vkd3d|amd_fidelityfx|ffx|nvngx') {
                        $d3dPct += $pVal
                    } else {
                        $osPct += $pVal
                    }
                }
            }
            if ($tname -match 'subrender|record|draw|render') {
                if (-not $State.LastInterval.HasDrawSplit) {
                    $State.LastInterval.HasDrawSplit = $true
                    $State.LastInterval.DbTitlePct   = $tPct
                    $State.LastInterval.DbKnPct      = $knPct
                    $State.LastInterval.DbD3dPct     = $d3dPct
                    $State.LastInterval.DbOsPct      = $osPct
                }
            } else {
                if (-not $State.LastInterval.HasOtherSplit) {
                    $State.LastInterval.HasOtherSplit = $true
                    $State.LastInterval.ObTitlePct    = $tPct
                    $State.LastInterval.ObKnPct       = $knPct
                    $State.LastInterval.ObD3dPct      = $d3dPct
                    $State.LastInterval.ObOsPct       = $osPct
                }
            }
            return $null
        }
    }

    if ($line -match $Script:RxShadowMem) {
        $State.ProcessRamMb.Add((ConvertTo-DoubleInvariant $Matches['proc_mb']))
        $State.HostCopiesCount.Add((ConvertTo-DoubleInvariant $Matches['copies_n']))
        $State.HostCopiesMb.Add((ConvertTo-DoubleInvariant $Matches['copies_mb']))
    }
    if ($line -match $Script:RxWorkingSet) {
        $State.WorkingSetMb.Add((ConvertTo-DoubleInvariant $Matches['ws_mb']))
    }
    if ($line -match $Script:RxCardCopies) {
        $State.CardCopiesMb.Add((ConvertTo-DoubleInvariant $Matches['card_copies_mb']))
    }
    if ($line -match $Script:RxHostMem) {
        $State.LayerCardMb.Add((ConvertTo-DoubleInvariant $Matches['layer_card_mb']))
    }
    if ($line -match $Script:RxCardBudget) {
        $State.VramUsedMb.Add((ConvertTo-DoubleInvariant $Matches['vram_used_mb']))
        $State.VramBudgetMb = ConvertTo-DoubleInvariant $Matches['vram_budget_mb']
    }

    return $null
}

function Read-LogFileShared {
    param([Parameter(Mandatory = $true)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        throw "Log file not found: $Path"
    }
    $resolved = (Resolve-Path -LiteralPath $Path).Path
    $state = New-ParserState -SourcePath $resolved
    $fs = [System.IO.FileStream]::new(
        $resolved,
        [System.IO.FileMode]::Open,
        [System.IO.FileAccess]::Read,
        [System.IO.FileShare]::ReadWrite
    )
    try {
        $sr = [System.IO.StreamReader]::new($fs, [System.Text.Encoding]::UTF8, $true)
        try {
            while ($null -ne ($line = $sr.ReadLine())) {
                $null = Step-ParserLine -State $state -RawLine $line
            }
        } finally {
            $sr.Dispose()
        }
    } finally {
        $fs.Dispose()
    }
    return $state
}

function Build-BenchmarkSummary {
    param(
        [Parameter(Mandatory = $true)]$State,
        [Parameter(Mandatory = $true)][string]$RunLabel,
        [int]$MinDrawsThreshold,
        [int]$WarmupSkip,
        [bool]$WarmupExplicit,
        [int]$WindowCap,
        [bool]$TakeFromEnd
    )

    $totalIntervals = $State.Intervals.Count
    $inWorld = @($State.Intervals | Where-Object { $_.Draws -ge $MinDrawsThreshold })
    $excludedLowDraw = $totalIntervals - $inWorld.Count

    if ($inWorld.Count -eq 0) {
        throw "No 3D in-world gameplay intervals with draws >= $MinDrawsThreshold found in '$($State.SourcePath)' (total intervals in log: $totalIntervals)."
    }

    $effectiveSkip = $WarmupSkip
    $warmupClamped = $false
    if ($effectiveSkip -ge $inWorld.Count) {
        if (-not $WarmupExplicit) {
            $effectiveSkip = 0
            $warmupClamped = $true
        } else {
            $effectiveSkip = [Math]::Max(0, $inWorld.Count - 1)
            $warmupClamped = $true
        }
    }

    $postWarmup = @($inWorld | Select-Object -Skip $effectiveSkip)
    $selected = if ($WindowCap -gt 0 -and $postWarmup.Count -gt $WindowCap) {
        if ($TakeFromEnd) {
            @($postWarmup | Select-Object -Last $WindowCap)
        } else {
            @($postWarmup | Select-Object -First $WindowCap)
        }
    } else {
        $postWarmup
    }

    [double[]]$fpsArr   = @($selected | ForEach-Object { [double]$_.Fps })
    [double[]]$fpsSort  = @($fpsArr | Sort-Object)
    [double[]]$msArr    = @($selected | ForEach-Object { [double]$_.Ms })
    [double[]]$prepArr  = @($selected | ForEach-Object { [double]$_.PrepMs })
    [double[]]$copyArr  = @($selected | ForEach-Object { [double]$_.CopyMs })
    [double[]]$copyMbA  = @($selected | ForEach-Object { [double]$_.CopyMb })
    [double[]]$gpuArr   = @($selected | ForEach-Object { [double]$_.GpuMs })
    [double[]]$backArr  = @($selected | ForEach-Object { [double]$_.BackMs })
    [double[]]$engArr   = @($selected | ForEach-Object { [double]$_.EngineWallMs })
    [double[]]$npwArr   = @($selected | ForEach-Object { [double]$_.NonPresentWallMs })
    [double[]]$nswArr   = @($selected | ForEach-Object { [double]$_.NonSubmitWallMs })
    [double[]]$drawsArr = @($selected | ForEach-Object { [double]$_.Draws })
    [double[]]$drawsSrt = @($drawsArr | Sort-Object)

    $presItems  = @($selected | Where-Object { $_.HasPresentWait -and $null -ne $_.PresentWaitMs })
    $hasPres    = ($presItems.Count -gt 0)
    $avgPresMs  = if ($hasPres) { Get-Average ([double[]]@($presItems | ForEach-Object { [double]$_.PresentWaitMs })) } else { $null }

    $recItems   = @($selected | Where-Object { $_.HasRec -and $null -ne $_.RecMs })
    $hasRec     = ($recItems.Count -gt 0)
    $avgRecMs   = if ($hasRec) { Get-Average ([double[]]@($recItems | ForEach-Object { [double]$_.RecMs })) } else { $null }
    $callItems  = @($recItems | Where-Object { $null -ne $_.CallsK })
    $avgCallsK  = if ($callItems.Count -gt 0) { Get-Average ([double[]]@($callItems | ForEach-Object { [double]$_.CallsK })) } else { $null }

    $pacingItems = @($selected | Where-Object { $null -ne $_.Pacing })
    $hasPacing   = ($pacingItems.Count -gt 0)
    $avgP95Ms    = if ($hasPacing) { Get-Average ([double[]]@($pacingItems | ForEach-Object { [double]$_.Pacing.P95Ms })) } else { $null }
    $avgP99Ms    = if ($hasPacing) { Get-Average ([double[]]@($pacingItems | ForEach-Object { [double]$_.Pacing.P99Ms })) } else { $null }
    $totalFrames = if ($hasPacing) { ($pacingItems | ForEach-Object { $_.Pacing.Frames } | Measure-Object -Sum).Sum } else { 0 }

    $binderItems   = @($selected | Where-Object { $null -ne $_.BinderCpuPct })
    $hasBinders    = ($binderItems.Count -gt 0)
    $avgBinderN    = if ($hasBinders) { Get-Average ([double[]]@($binderItems | ForEach-Object { [double]$_.BinderThreads })) } else { $null }
    $avgBinderPc   = if ($hasBinders) { Get-Average ([double[]]@($binderItems | ForEach-Object { [double]$_.BinderCpuPct })) } else { $null }
    $schedItems    = @($binderItems | Where-Object { $null -ne $_.BinderSchedMs })
    $avgBindSched  = if ($schedItems.Count -gt 0) { Get-Average ([double[]]@($schedItems | ForEach-Object { [double]$_.BinderSchedMs })) } else { $null }

    $barItems      = @($selected | Where-Object { $_.HasBarriers -and $null -ne $_.BarriersEmit })
    $hasBarriers   = ($barItems.Count -gt 0)
    $avgBarRaw     = if ($hasBarriers) { Get-Average ([double[]]@($barItems | ForEach-Object { [double]$_.BarriersRaw })) } else { $null }
    $avgBarEmit    = if ($hasBarriers) { Get-Average ([double[]]@($barItems | ForEach-Object { [double]$_.BarriersEmit })) } else { $null }
    $avgBarEmptySk = if ($hasBarriers) { Get-Average ([double[]]@($barItems | ForEach-Object { [double]$_.BarriersEmptySk })) } else { $null }

    $dbItems = @($selected | Where-Object { $_.HasDrawSplit })
    $hasDb   = ($dbItems.Count -gt 0)
    $dbSplit = if ($hasDb) {
        [pscustomobject]@{
            Samples  = $dbItems.Count
            TitlePct = Get-Average ([double[]]@($dbItems | ForEach-Object { [double]$_.DbTitlePct }))
            KnPct    = Get-Average ([double[]]@($dbItems | ForEach-Object { [double]$_.DbKnPct }))
            D3dPct   = Get-Average ([double[]]@($dbItems | ForEach-Object { [double]$_.DbD3dPct }))
            OsPct    = Get-Average ([double[]]@($dbItems | ForEach-Object { [double]$_.DbOsPct }))
        }
    } else { $null }

    $obItems = @($selected | Where-Object { $_.HasOtherSplit })
    $hasOb   = ($obItems.Count -gt 0)
    $obSplit = if ($hasOb) {
        [pscustomobject]@{
            Samples  = $obItems.Count
            TitlePct = Get-Average ([double[]]@($obItems | ForEach-Object { [double]$_.ObTitlePct }))
            KnPct    = Get-Average ([double[]]@($obItems | ForEach-Object { [double]$_.ObKnPct }))
            D3dPct   = Get-Average ([double[]]@($obItems | ForEach-Object { [double]$_.ObD3dPct }))
            OsPct    = Get-Average ([double[]]@($obItems | ForEach-Object { [double]$_.ObOsPct }))
        }
    } else { $null }

    $gameplaySec = $selected.Count * 5

    return [pscustomobject]@{
        Label               = $RunLabel
        SourcePath          = $State.SourcePath
        Adapter             = $State.Adapter
        AdapterVramMb       = $State.AdapterVramMb
        Resolution          = $State.Resolution
        Recomp              = $State.Recomp
        FastList            = $State.FastList
        MinDrawsThreshold   = $MinDrawsThreshold
        TotalLogIntervals   = $totalIntervals
        ExcludedMenuCount   = $excludedLowDraw
        QualifyingInWorld   = $inWorld.Count
        SkippedWarmup       = $effectiveSkip
        WarmupClamped       = $warmupClamped
        AnalyzedIntervals   = $selected.Count
        GameplaySeconds     = $gameplaySec
        TotalFrames         = $totalFrames
        AvgDraws            = Get-Average $drawsArr
        MinDrawsObs         = $drawsSrt[0]
        MaxDrawsObs         = $drawsSrt[$drawsSrt.Count - 1]
        AvgFps              = Get-Average $fpsArr
        MedianFps           = Get-Percentile -SortedValues $fpsSort -Percentile 50.0
        P5Fps               = Get-Percentile -SortedValues $fpsSort -Percentile 5.0
        MinFps              = $fpsSort[0]
        MaxFps              = $fpsSort[$fpsSort.Count - 1]
        AvgFrameMs          = Get-Average $msArr
        HasPacing           = $hasPacing
        AvgPresentP95Ms     = $avgP95Ms
        AvgPresentP99Ms     = $avgP99Ms
        HasRec              = $hasRec
        AvgRecMs            = $avgRecMs
        AvgCallsK           = $avgCallsK
        AvgPrepMs           = Get-Average $prepArr
        AvgCopyMs           = Get-Average $copyArr
        AvgCopyMb           = Get-Average $copyMbA
        AvgGpuMs            = Get-Average $gpuArr
        HasPresentWait      = $hasPres
        AvgPresentWaitMs    = $avgPresMs
        AvgBackMs           = Get-Average $backArr
        AvgNonPresentWallMs = if ($hasPres) { Get-Average $npwArr } else { $null }
        AvgEngineWallMs     = if ($hasPres) { Get-Average $engArr } else { $null }
        AvgNonSubmitWallMs  = Get-Average $nswArr
        HasBinders          = $hasBinders
        AvgBinderThreads    = $avgBinderN
        AvgBinderCpuPct     = $avgBinderPc
        AvgBinderSchedMs    = $avgBindSched
        HasBarriers         = $hasBarriers
        AvgBarriersRaw      = $avgBarRaw
        AvgBarriersEmit     = $avgBarEmit
        AvgBarriersEmptySk  = $avgBarEmptySk
        DrawBinderSplit     = $dbSplit
        OtherBusySplit      = $obSplit
        AvgProcessRamMb     = if ($State.ProcessRamMb.Count -gt 0) { Get-Average ([double[]]$State.ProcessRamMb.ToArray()) } else { $null }
        PeakProcessRamMb    = if ($State.ProcessRamMb.Count -gt 0) { ($State.ProcessRamMb | Measure-Object -Maximum).Maximum } else { $null }
        AvgWorkingSetMb     = if ($State.WorkingSetMb.Count -gt 0) { Get-Average ([double[]]$State.WorkingSetMb.ToArray()) } else { $null }
        AvgHostCopiesMb     = if ($State.HostCopiesMb.Count -gt 0) { Get-Average ([double[]]$State.HostCopiesMb.ToArray()) } else { $null }
        AvgHostCopiesCount  = if ($State.HostCopiesCount.Count -gt 0) { Get-Average ([double[]]$State.HostCopiesCount.ToArray()) } else { $null }
        AvgCardCopiesMb     = if ($State.CardCopiesMb.Count -gt 0) { Get-Average ([double[]]$State.CardCopiesMb.ToArray()) } else { $null }
        AvgLayerCardMb      = if ($State.LayerCardMb.Count -gt 0) { Get-Average ([double[]]$State.LayerCardMb.ToArray()) } else { $null }
        PeakVramUsedMb      = if ($State.VramUsedMb.Count -gt 0) { ($State.VramUsedMb | Measure-Object -Maximum).Maximum } else { $null }
        VramBudgetMb        = if ($State.VramBudgetMb -gt 0) { $State.VramBudgetMb } else { $null }
    }
}

function Fmt-Num {
    param($Value, [string]$Format = '0.00', [string]$Suffix = '')
    if ($null -eq $Value) { return 'n/a' }
    return ([double]$Value).ToString($Format, $Inv) + $Suffix
}

function Fmt-Signed {
    param([double]$Delta, [string]$Format = '0.00', [string]$Suffix = '')
    $sign = if ($Delta -gt 0.00005) { '+' } elseif ($Delta -lt -0.00005) { '-' } else { ' ' }
    $abs  = [Math]::Abs($Delta).ToString($Format, $Inv)
    return "$sign$abs$Suffix"
}

function Format-SingleReport {
    param([Parameter(Mandatory = $true)]$S)
    $lines = [System.Collections.Generic.List[string]]::new()
    $fileLeaf = Split-Path -Leaf $S.SourcePath

    $lines.Add("================================================================================")
    $lines.Add(("  KESTREL-NEXT 3D IN-WORLD BENCHMARK REPORT  [{0}]" -f $S.Label))
    $lines.Add("================================================================================")
    $lines.Add(("  Log File        : {0}" -f $S.SourcePath))
    if ($S.Adapter -or $S.Resolution -or $S.Recomp) {
        $hwParts = [System.Collections.Generic.List[string]]::new()
        if ($S.Adapter)    { $hwParts.Add("$($S.Adapter) ($($S.AdapterVramMb) MB)") }
        if ($S.Resolution) { $hwParts.Add($S.Resolution) }
        if ($S.Recomp)     { $hwParts.Add("kn-recomp: $($S.Recomp)") }
        if ($S.FastList)   { $hwParts.Add("KN_FAST_LIST=$($S.FastList)") }
        $lines.Add(("  Session Context : {0}" -f ($hwParts -join ' | ')))
    }
    $warmupNote = if ($S.WarmupClamped) { " (auto-clamped for short log)" } else { "" }
    $framesNote = if ($S.TotalFrames -gt 0) { ", $($S.TotalFrames) rendered frames" } else { "" }
    $lines.Add(("  3D Window       : {0} intervals (~{1}s pure 3D gameplay{2})" -f $S.AnalyzedIntervals, $S.GameplaySeconds, $framesNote))
    $lines.Add(("  Filter Hygiene  : draws >= {0}/f | skipped {1} warmup ({2}s){3} | excluded {4} menu/pause intervals" -f `
        $S.MinDrawsThreshold, $S.SkippedWarmup, ($S.SkippedWarmup * 5), $warmupNote, $S.ExcludedMenuCount))
    $lines.Add(("  Scene Draw Load : {0} avg draws/frame (range: {1} .. {2} draws/f)" -f `
        (Fmt-Num $S.AvgDraws '0'), (Fmt-Num $S.MinDrawsObs '0'), (Fmt-Num $S.MaxDrawsObs '0')))
    $lines.Add("--------------------------------------------------------------------------------")
    $lines.Add("  THROUGHPUT & FRAME PACING")
    $lines.Add(("    Avg FPS                    : {0}" -f (Fmt-Num $S.AvgFps '0.00' ' fps')))
    $lines.Add(("    Median FPS                 : {0}" -f (Fmt-Num $S.MedianFps '0.00' ' fps')))
    $lines.Add(("    Worst 5s Window (p5 / min) : {0} / {1}" -f (Fmt-Num $S.P5Fps '0.00' ' fps'), (Fmt-Num $S.MinFps '0.00' ' fps')))
    $lines.Add(("    Peak 5s Window FPS         : {0}" -f (Fmt-Num $S.MaxFps '0.00' ' fps')))
    $lines.Add(("    Avg Frame Time             : {0}" -f (Fmt-Num $S.AvgFrameMs '0.00' ' ms/frame')))
    if ($S.HasPacing) {
        $lines.Add(("    Present Interval p95 / p99 : {0} / {1}" -f (Fmt-Num $S.AvgPresentP95Ms '0.00' ' ms'), (Fmt-Num $S.AvgPresentP99Ms '0.00' ' ms')))
    }

    $lines.Add("--------------------------------------------------------------------------------")
    $lines.Add("  FRAME WALL-CLOCK & PARALLEL CPU LEDGER (per frame)")
    if ($S.HasPresentWait -and $null -ne $S.AvgPresentWaitMs) {
        $presShare = if ($S.AvgFrameMs -gt 0) { ($S.AvgPresentWaitMs / $S.AvgFrameMs) * 100.0 } else { 0.0 }
        $lines.Add(("    Present Flip-Queue Wait    : {0} ({1} of frame — GPU backpressure)" -f `
            (Fmt-Num $S.AvgPresentWaitMs '0.00' ' ms/f'), (Fmt-Num $presShare '0.0' '%')))
        $lines.Add(("    CPU Wall Outside Present   : {0} (~{1} CPU ceiling)" -f `
            (Fmt-Num $S.AvgNonPresentWallMs '0.00' ' ms/f'), `
            (Fmt-Num $(if ($S.AvgNonPresentWallMs -gt 0.1) { 1000.0 / $S.AvgNonPresentWallMs } else { 0.0 }) '0' ' fps')))
    }
    $lines.Add(("    Preparing Submit Wall      : {0}" -f (Fmt-Num $S.AvgPrepMs '0.00' ' ms/f')))
    $lines.Add(("      └─ Copy Uploads          : {0} ({1})" -f (Fmt-Num $S.AvgCopyMs '0.00' ' ms/f'), (Fmt-Num $S.AvgCopyMb '0.00' ' MB/f')))
    $lines.Add(("    Submit Fence Wait (GPU)    : {0}" -f (Fmt-Num $S.AvgGpuMs '0.00' ' ms/f')))
    if ($S.AvgBackMs -gt 0.001) {
        $lines.Add(("    GPU Readback               : {0}" -f (Fmt-Num $S.AvgBackMs '0.00' ' ms/f')))
    }
    if ($S.HasPresentWait -and $null -ne $S.AvgEngineWallMs) {
        $lines.Add(("    Engine / Parallel Overlap  : {0}" -f (Fmt-Num $S.AvgEngineWallMs '0.00' ' ms/f')))
    } else {
        $lines.Add(("    Non-Submit Wall (Title+Pr) : {0}" -f (Fmt-Num $S.AvgNonSubmitWallMs '0.00' ' ms/f')))
    }
    if ($S.HasRec) {
        $callsTag = if ($null -ne $S.AvgCallsK) { " [{0}k calls/f]" -f ($S.AvgCallsK.ToString('0.0', $Inv)) } else { '' }
        $perT = $S.AvgRecMs / 8.0
        $lines.Add(("    8-Thread Recording Sum     : {0}{1} (~{2}/thread @ 8T)" -f `
            (Fmt-Num $S.AvgRecMs '0.00' ' ms/f'), $callsTag, (Fmt-Num $perT '0.00' ' ms')))
    } else {
        $lines.Add("    8-Thread Recording Sum     : n/a (classic pre-v0.13 log format)")
    }
    if ($S.HasBarriers -and $null -ne $S.AvgBarriersRaw -and $null -ne $S.AvgBarriersEmit) {
        $bPct = if ($S.AvgBarriersRaw -gt 0) { (($S.AvgBarriersRaw - $S.AvgBarriersEmit) / $S.AvgBarriersRaw) * 100.0 } else { 0.0 }
        $lines.Add(("    Global Barriers / Frame    : {0} -> {1} (-{2} stalls, {3} empty Barrier calls skipped)" -f `
            (Fmt-Num $S.AvgBarriersRaw '0.0'), (Fmt-Num $S.AvgBarriersEmit '0.0'), `
            (Fmt-Num $bPct '0' '%'), (Fmt-Num $S.AvgBarriersEmptySk '0.0')))
    }
    if ($S.HasPresentWait -and $null -ne $S.AvgPresentWaitMs -and $S.AvgFrameMs -gt 0) {
        $gpuShare = (($S.AvgPresentWaitMs + $S.AvgGpuMs) / $S.AvgFrameMs) * 100.0
        $diag = if ($gpuShare -ge 45.0) {
            "GPU-BOUND ({0}% waiting on GPU flip/fences; CPU finishes in {1})" -f `
                ($gpuShare.ToString('0.0', $Inv)), (Fmt-Num $S.AvgNonPresentWallMs '0.00' ' ms/f')
        } else {
            "CPU / ENGINE-BOUND (GPU wait only {0}% of frame)" -f ($gpuShare.ToString('0.0', $Inv))
        }
        $lines.Add(("    Bottleneck Diagnosis       : {0}" -f $diag))
    }

    if ($S.HasBinders -or $null -ne $S.DrawBinderSplit -or $null -ne $S.OtherBusySplit) {
        $lines.Add("--------------------------------------------------------------------------------")
        $lines.Add("  SAMPLED MODULE CPU SPLIT (KN_THREAD_CPU / KN_THREAD_SAMPLE)")
        if ($S.HasBinders) {
            $schedTag = if ($null -ne $S.AvgBinderSchedMs) { ", {0} scheduled CPU" -f (Fmt-Num $S.AvgBinderSchedMs '0.00' ' ms/f') } else { '' }
            $lines.Add(("    Threads Binding Draws      : {0} threads ({1} combined core CPU{2})" -f `
                (Fmt-Num $S.AvgBinderThreads '0.0'), (Fmt-Num $S.AvgBinderCpuPct '0.0' '%'), $schedTag))
        }
        if ($null -ne $S.DrawBinderSplit) {
            $db = $S.DrawBinderSplit
            $lines.Add(("    Draw-Binders IP Split      : title {0} | kestrel-next {1} | d3d12+drv {2} | os {3}" -f `
                (Fmt-Num $db.TitlePct '0.0' '%'), (Fmt-Num $db.KnPct '0.0' '%'), (Fmt-Num $db.D3dPct '0.0' '%'), (Fmt-Num $db.OsPct '0.0' '%')))
        }
        if ($null -ne $S.OtherBusySplit) {
            $ob = $S.OtherBusySplit
            $lines.Add(("    Other-Busy IP Split        : title {0} | kestrel-next {1} | d3d12+drv {2} | os {3}" -f `
                (Fmt-Num $ob.TitlePct '0.0' '%'), (Fmt-Num $ob.KnPct '0.0' '%'), (Fmt-Num $ob.D3dPct '0.0' '%'), (Fmt-Num $ob.OsPct '0.0' '%')))
        }
    }

    if ($null -ne $S.AvgProcessRamMb -or $null -ne $S.AvgWorkingSetMb -or $null -ne $S.AvgCardCopiesMb -or $null -ne $S.PeakVramUsedMb) {
        $lines.Add("--------------------------------------------------------------------------------")
        $lines.Add("  MEMORY & VRAM FOOTPRINT")
        if ($null -ne $S.AvgProcessRamMb) {
            $lines.Add(("    Process Private & Resident : {0} avg ({1} peak)" -f `
                (Fmt-Num $S.AvgProcessRamMb '0' ' MB'), (Fmt-Num $S.PeakProcessRamMb '0' ' MB')))
        }
        if ($null -ne $S.AvgWorkingSetMb) {
            $lines.Add(("    Working Set                : {0} avg" -f (Fmt-Num $S.AvgWorkingSetMb '0' ' MB')))
        }
        if ($null -ne $S.AvgHostCopiesMb) {
            $lines.Add(("    Host Copies Alive          : {0} ({1} buffers)" -f `
                (Fmt-Num $S.AvgHostCopiesMb '0' ' MB'), (Fmt-Num $S.AvgHostCopiesCount '0')))
        }
        if ($null -ne $S.AvgCardCopiesMb) {
            $lines.Add(("    Host Copies in Card Memory : {0}" -f (Fmt-Num $S.AvgCardCopiesMb '0' ' MB')))
        }
        if ($null -ne $S.PeakVramUsedMb) {
            $bTag = if ($null -ne $S.VramBudgetMb) { " / $(Fmt-Num $S.VramBudgetMb '0' ' MB') budget" } else { '' }
            $lines.Add(("    Card VRAM Peak Used        : {0}{1}" -f (Fmt-Num $S.PeakVramUsedMb '0' ' MB'), $bTag))
        } elseif ($null -ne $S.AvgLayerCardMb) {
            $lines.Add(("    Layer Card Pool Total      : {0}" -f (Fmt-Num $S.AvgLayerCardMb '0' ' MB')))
        }
    }
    $lines.Add("================================================================================")
    return ($lines -join "`r`n")
}

function Format-DeltaTable {
    param(
        [Parameter(Mandatory = $true)]$Base,
        [Parameter(Mandatory = $true)]$Cand
    )
    $rows = [System.Collections.Generic.List[object]]::new()

    function Add-DeltaRow {
        param(
            [string]$Metric,
            $BVal,
            $CVal,
            [string]$Fmt = '0.00',
            [string]$Unit = '',
            [ValidateSet('HigherBetter', 'LowerBetter', 'Context', 'PercentagePoints')]
            [string]$Polarity = 'HigherBetter'
        )
        if ($null -eq $BVal -and $null -eq $CVal) {
            return
        }
        $bStr = if ($null -ne $BVal) { ([double]$BVal).ToString($Fmt, $Inv) + $Unit } else { 'n/a' }
        $cStr = if ($null -ne $CVal) { ([double]$CVal).ToString($Fmt, $Inv) + $Unit } else { 'n/a' }
        $dStr = 'n/a'
        $verdict = ''

        if ($null -ne $BVal -and $null -ne $CVal) {
            $b = [double]$BVal
            $c = [double]$CVal
            $diff = $c - $b
            if ($Polarity -eq 'PercentagePoints') {
                $dStr = "{0} pp" -f (Fmt-Signed -Delta $diff -Format $Fmt)
                if ([Math]::Abs($diff) -lt 0.5) {
                    $verdict = 'NEUTRAL'
                } elseif ($diff -lt 0) {
                    $verdict = 'LOWER'
                } else {
                    $verdict = 'HIGHER'
                }
            } else {
                $pct = if ([Math]::Abs($b) -gt 1e-6) { ($diff / $b) * 100.0 } else { 0.0 }
                $dStr = "{0} ({1}%)" -f (Fmt-Signed -Delta $diff -Format $Fmt -Suffix $Unit), (Fmt-Signed -Delta $pct -Format '0.0')
                if ($Polarity -eq 'Context') {
                    $verdict = if ([Math]::Abs($pct) -le 5.0) { 'MATCHED' } else { 'SCENE SHIFT' }
                } elseif ([Math]::Abs($pct) -lt 1.0 -and [Math]::Abs($diff) -lt 0.15) {
                    $verdict = 'NEUTRAL'
                } elseif ($Polarity -eq 'HigherBetter') {
                    $verdict = if ($diff -gt 0) { 'SPEEDUP' } else { 'REGRESSION' }
                } elseif ($Polarity -eq 'LowerBetter') {
                    $verdict = if ($diff -lt 0) { 'SPEEDUP' } else { 'REGRESSION' }
                }
            }
        }
        $rows.Add([pscustomobject]@{
            Metric    = $Metric
            Baseline  = $bStr
            Candidate = $cStr
            Delta     = $dStr
            Verdict   = $verdict
        })
    }

    Add-DeltaRow -Metric '3D Gameplay Window (s)'     -BVal $Base.GameplaySeconds   -CVal $Cand.GameplaySeconds   -Fmt '0'    -Unit 's'   -Polarity 'Context'
    Add-DeltaRow -Metric 'Avg Draws / Frame'          -BVal $Base.AvgDraws          -CVal $Cand.AvgDraws          -Fmt '0'    -Unit ''    -Polarity 'Context'
    Add-DeltaRow -Metric 'Avg FPS'                    -BVal $Base.AvgFps            -CVal $Cand.AvgFps            -Fmt '0.00' -Unit ''    -Polarity 'HigherBetter'
    Add-DeltaRow -Metric 'Median FPS'                 -BVal $Base.MedianFps         -CVal $Cand.MedianFps         -Fmt '0.00' -Unit ''    -Polarity 'HigherBetter'
    Add-DeltaRow -Metric 'Worst 5s FPS (p5)'          -BVal $Base.P5Fps             -CVal $Cand.P5Fps             -Fmt '0.00' -Unit ''    -Polarity 'HigherBetter'
    Add-DeltaRow -Metric 'Worst 5s FPS (min)'         -BVal $Base.MinFps            -CVal $Cand.MinFps            -Fmt '0.00' -Unit ''    -Polarity 'HigherBetter'
    Add-DeltaRow -Metric 'Peak 5s FPS'                -BVal $Base.MaxFps            -CVal $Cand.MaxFps            -Fmt '0.00' -Unit ''    -Polarity 'HigherBetter'
    Add-DeltaRow -Metric 'Avg Frame Time (ms/f)'      -BVal $Base.AvgFrameMs        -CVal $Cand.AvgFrameMs        -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
    if ($Base.HasPacing -or $Cand.HasPacing) {
        Add-DeltaRow -Metric 'Present p95 (ms)'       -BVal $Base.AvgPresentP95Ms   -CVal $Cand.AvgPresentP95Ms   -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
        Add-DeltaRow -Metric 'Present p99 (ms)'       -BVal $Base.AvgPresentP99Ms   -CVal $Cand.AvgPresentP99Ms   -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
    }
    if ($Base.HasPresentWait -or $Cand.HasPresentWait) {
        Add-DeltaRow -Metric 'Present GPU Wait (ms/f)'  -BVal $Base.AvgPresentWaitMs    -CVal $Cand.AvgPresentWaitMs    -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
        Add-DeltaRow -Metric 'CPU Wall Ex-Present (ms)' -BVal $Base.AvgNonPresentWallMs -CVal $Cand.AvgNonPresentWallMs -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
    }
    if ($Base.HasRec -or $Cand.HasRec) {
        Add-DeltaRow -Metric '8T Recording Sum (ms/f)'  -BVal $Base.AvgRecMs          -CVal $Cand.AvgRecMs          -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
        if ($null -ne $Base.AvgCallsK -or $null -ne $Cand.AvgCallsK) {
            Add-DeltaRow -Metric 'Recording Calls/f'  -BVal $Base.AvgCallsK         -CVal $Cand.AvgCallsK         -Fmt '0.0'  -Unit 'k'   -Polarity 'Context'
        }
    }
    if ($Base.HasBarriers -or $Cand.HasBarriers) {
        Add-DeltaRow -Metric 'Global Barriers Emitted/f' -BVal $Base.AvgBarriersEmit -CVal $Cand.AvgBarriersEmit -Fmt '0.0' -Unit '' -Polarity 'LowerBetter'
    }
    Add-DeltaRow -Metric 'Preparing CPU (ms/f)'       -BVal $Base.AvgPrepMs         -CVal $Cand.AvgPrepMs         -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
    Add-DeltaRow -Metric 'Copy Upload (ms/f)'         -BVal $Base.AvgCopyMs         -CVal $Cand.AvgCopyMs         -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
    Add-DeltaRow -Metric 'Submit Fence Wait (ms/f)'   -BVal $Base.AvgGpuMs          -CVal $Cand.AvgGpuMs          -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'
    Add-DeltaRow -Metric 'Non-Submit Wall (ms/f)'     -BVal $Base.AvgNonSubmitWallMs -CVal $Cand.AvgNonSubmitWallMs -Fmt '0.00' -Unit ' ms' -Polarity 'LowerBetter'

    if ($Base.HasBinders -or $Cand.HasBinders) {
        Add-DeltaRow -Metric 'Draw-Binder CPU Sum'    -BVal $Base.AvgBinderCpuPct   -CVal $Cand.AvgBinderCpuPct   -Fmt '0.0'  -Unit '%'   -Polarity 'PercentagePoints'
    }
    if ($null -ne $Base.DrawBinderSplit -or $null -ne $Cand.DrawBinderSplit) {
        $bKn  = if ($null -ne $Base.DrawBinderSplit) { $Base.DrawBinderSplit.KnPct } else { $null }
        $cKn  = if ($null -ne $Cand.DrawBinderSplit) { $Cand.DrawBinderSplit.KnPct } else { $null }
        $bTit = if ($null -ne $Base.DrawBinderSplit) { $Base.DrawBinderSplit.TitlePct } else { $null }
        $cTit = if ($null -ne $Cand.DrawBinderSplit) { $Cand.DrawBinderSplit.TitlePct } else { $null }
        $bD3d = if ($null -ne $Base.DrawBinderSplit) { $Base.DrawBinderSplit.D3dPct } else { $null }
        $cD3d = if ($null -ne $Cand.DrawBinderSplit) { $Cand.DrawBinderSplit.D3dPct } else { $null }
        Add-DeltaRow -Metric 'Draw-Binders kestrel-next%' -BVal $bKn  -CVal $cKn  -Fmt '0.0' -Unit '%' -Polarity 'PercentagePoints'
        Add-DeltaRow -Metric 'Draw-Binders title%'        -BVal $bTit -CVal $cTit -Fmt '0.0' -Unit '%' -Polarity 'PercentagePoints'
        Add-DeltaRow -Metric 'Draw-Binders d3d12+drv%'    -BVal $bD3d -CVal $cD3d -Fmt '0.0' -Unit '%' -Polarity 'PercentagePoints'
    }

    $bHdr = $Base.Label
    $cHdr = $Cand.Label
    $out = [System.Collections.Generic.List[string]]::new()
    $out.Add("")
    $out.Add("========================================================================================")
    $out.Add(("  A/B DELTA (Δ) REGRESSION / SPEEDUP TABLE  [{0}  -->  {1}]" -f $bHdr, $cHdr))
    $out.Add("========================================================================================")
    $fmtRow = "  {0,-28} | {1,12} | {2,12} | {3,19} | {4,-10}"
    $out.Add(($fmtRow -f 'Metric', $bHdr, $cHdr, 'Delta (Δ)', 'Verdict'))
    $out.Add("  -----------------------------+--------------+--------------+---------------------+-----------")
    foreach ($r in $rows) {
        $out.Add(($fmtRow -f $r.Metric, $r.Baseline, $r.Candidate, $r.Delta, $r.Verdict))
    }
    $out.Add("========================================================================================")

    return [pscustomobject]@{
        ConsoleText = ($out -join "`r`n")
        Rows        = $rows
    }
}

function Build-MarkdownReport {
    param(
        [Parameter(Mandatory = $true)]$Primary,
        $Baseline = $null,
        $DeltaObj = $null
    )
    $md = [System.Collections.Generic.List[string]]::new()
    $stampIso = (Get-Date).ToString('yyyy-MM-dd HH:mm:ss')
    $md.Add("# Kestrel-Next 3D In-World Benchmark Report")
    $md.Add("")
    $md.Add("- **Generated**: $stampIso")
    $md.Add("- **Log Analyzed**: ``$($Primary.SourcePath)``")
    if ($Primary.Adapter)    { $md.Add("- **Adapter**: $($Primary.Adapter) ($($Primary.AdapterVramMb) MB)") }
    if ($Primary.Resolution) { $md.Add("- **Resolution**: $($Primary.Resolution)") }
    if ($Primary.Recomp)     { $md.Add("- **Recompiler**: $($Primary.Recomp)") }
    if ($Primary.FastList)   { $md.Add("- **KN_FAST_LIST**: ``$($Primary.FastList)``") }
    $md.Add("- **3D Gameplay Window**: $($Primary.AnalyzedIntervals) intervals (~$($Primary.GameplaySeconds)s, ``draws >= $($Primary.MinDrawsThreshold)``/frame, $($Primary.SkippedWarmup) warmup skipped, $($Primary.ExcludedMenuCount) menu/pause excluded)")
    $md.Add("- **Scene Draw Load**: $(Fmt-Num $Primary.AvgDraws '0') avg draws/frame ($(Fmt-Num $Primary.MinDrawsObs '0') .. $(Fmt-Num $Primary.MaxDrawsObs '0'))")
    $md.Add("")

    if ($null -ne $Baseline -and $null -ne $DeltaObj) {
        $md.Add("## A/B Delta (Δ) Comparison (``$($Baseline.Label)`` vs ``$($Primary.Label)``)")
        $md.Add("")
        $md.Add("- **Baseline Log**: ``$($Baseline.SourcePath)``")
        $md.Add("")
        $md.Add("| Metric | $($Baseline.Label) | $($Primary.Label) | Delta (Δ) | Verdict |")
        $md.Add("| :--- | ---: | ---: | ---: | :--- |")
        foreach ($r in $DeltaObj.Rows) {
            $md.Add("| $($r.Metric) | $($r.Baseline) | $($r.Candidate) | $($r.Delta) | **$($r.Verdict)** |")
        }
        $md.Add("")
    }

    $md.Add("## Summary Metrics (``$($Primary.Label)``)")
    $md.Add("")
    $md.Add("| Metric | Value |")
    $md.Add("| :--- | ---: |")
    $md.Add("| Avg FPS | $(Fmt-Num $Primary.AvgFps '0.00' ' fps') |")
    $md.Add("| Median FPS | $(Fmt-Num $Primary.MedianFps '0.00' ' fps') |")
    $md.Add("| Worst 5s Window (p5 / min) | $(Fmt-Num $Primary.P5Fps '0.00' ' fps') / $(Fmt-Num $Primary.MinFps '0.00' ' fps') |")
    $md.Add("| Peak 5s Window FPS | $(Fmt-Num $Primary.MaxFps '0.00' ' fps') |")
    $md.Add("| Avg Frame Time | $(Fmt-Num $Primary.AvgFrameMs '0.00' ' ms/frame') |")
    if ($Primary.HasPacing) {
        $md.Add("| Present p95 / p99 | $(Fmt-Num $Primary.AvgPresentP95Ms '0.00' ' ms') / $(Fmt-Num $Primary.AvgPresentP99Ms '0.00' ' ms') |")
    }
    if ($Primary.HasPresentWait -and $null -ne $Primary.AvgPresentWaitMs) {
        $presShare = if ($Primary.AvgFrameMs -gt 0) { ($Primary.AvgPresentWaitMs / $Primary.AvgFrameMs) * 100.0 } else { 0.0 }
        $md.Add("| Present Flip-Queue Wait (ms/f) | $(Fmt-Num $Primary.AvgPresentWaitMs '0.00' ' ms') ($(Fmt-Num $presShare '0.0' '%') of frame) |")
        $md.Add("| CPU Wall Outside Present (ms/f) | $(Fmt-Num $Primary.AvgNonPresentWallMs '0.00' ' ms') |")
    }
    if ($Primary.HasRec) {
        $cTag = if ($null -ne $Primary.AvgCallsK) { " ($($Primary.AvgCallsK.ToString('0.0', $Inv))k calls/f, ~$(Fmt-Num ($Primary.AvgRecMs / 8.0) '0.00' ' ms')/thread @ 8T)" } else { '' }
        $md.Add("| 8-Thread Recording Sum (ms/f) | $(Fmt-Num $Primary.AvgRecMs '0.00' ' ms')$cTag |")
    }
    if ($Primary.HasBarriers -and $null -ne $Primary.AvgBarriersRaw -and $null -ne $Primary.AvgBarriersEmit) {
        $bPct = if ($Primary.AvgBarriersRaw -gt 0) { (($Primary.AvgBarriersRaw - $Primary.AvgBarriersEmit) / $Primary.AvgBarriersRaw) * 100.0 } else { 0.0 }
        $md.Add("| Global Barriers / Frame | $(Fmt-Num $Primary.AvgBarriersRaw '0.0') -> $(Fmt-Num $Primary.AvgBarriersEmit '0.0') (-$(Fmt-Num $bPct '0' '%') stalls, $(Fmt-Num $Primary.AvgBarriersEmptySk '0.0') empty Barrier calls skipped) |")
    }
    $md.Add("| Preparing Submit Wall (ms/f) | $(Fmt-Num $Primary.AvgPrepMs '0.00' ' ms') |")
    $md.Add("| Copy Uploads (ms/f) | $(Fmt-Num $Primary.AvgCopyMs '0.00' ' ms') ($(Fmt-Num $Primary.AvgCopyMb '0.00' ' MB/f')) |")
    $md.Add("| Submit Fence Wait (ms/f) | $(Fmt-Num $Primary.AvgGpuMs '0.00' ' ms') |")
    if ($Primary.HasPresentWait -and $null -ne $Primary.AvgEngineWallMs) {
        $md.Add("| Engine / Parallel Overlap (ms/f) | $(Fmt-Num $Primary.AvgEngineWallMs '0.00' ' ms') |")
    } else {
        $md.Add("| Non-Submit Wall (ms/f) | $(Fmt-Num $Primary.AvgNonSubmitWallMs '0.00' ' ms') |")
    }
    if ($null -ne $Primary.DrawBinderSplit) {
        $db = $Primary.DrawBinderSplit
        $md.Add("| Draw-Binders IP Split | title $(Fmt-Num $db.TitlePct '0.0' '%') \| kestrel-next $(Fmt-Num $db.KnPct '0.0' '%') \| d3d12+drv $(Fmt-Num $db.D3dPct '0.0' '%') \| os $(Fmt-Num $db.OsPct '0.0' '%') |")
    }
    if ($null -ne $Primary.OtherBusySplit) {
        $ob = $Primary.OtherBusySplit
        $md.Add("| Other-Busy IP Split | title $(Fmt-Num $ob.TitlePct '0.0' '%') \| kestrel-next $(Fmt-Num $ob.KnPct '0.0' '%') \| d3d12+drv $(Fmt-Num $ob.D3dPct '0.0' '%') \| os $(Fmt-Num $ob.OsPct '0.0' '%') |")
    }
    $md.Add("")
    return ($md -join "`r`n")
}

# ==============================================================================
# MODE 1: OFFLINE / POST-RUN LOG ANALYSIS (-AnalyzeLog)
# ==============================================================================
$WarmupWasExplicit = $PSBoundParameters.ContainsKey('SkipWarmupIntervals')

if ($AnalyzeLog) {
    $candLabel = if ($Label) { $Label } elseif ($BaselineLog) { 'Candidate' } else { Split-Path -Leaf $AnalyzeLog }
    $candState = Read-LogFileShared -Path $AnalyzeLog
    $candSum   = Build-BenchmarkSummary `
        -State $candState `
        -RunLabel $candLabel `
        -MinDrawsThreshold $MinDraws `
        -WarmupSkip $SkipWarmupIntervals `
        -WarmupExplicit $WarmupWasExplicit `
        -WindowCap $WindowIntervals `
        -TakeFromEnd ([bool]$FromEnd)

    $baseSum  = $null
    $deltaObj = $null
    if ($BaselineLog) {
        $baseState = Read-LogFileShared -Path $BaselineLog
        $baseSum   = Build-BenchmarkSummary `
            -State $baseState `
            -RunLabel $BaselineLabel `
            -MinDrawsThreshold $MinDraws `
            -WarmupSkip $SkipWarmupIntervals `
            -WarmupExplicit $WarmupWasExplicit `
            -WindowCap $WindowIntervals `
            -TakeFromEnd ([bool]$FromEnd)
        Write-Host (Format-SingleReport -S $baseSum)
        Write-Host ''
    }

    Write-Host (Format-SingleReport -S $candSum)

    if ($null -ne $baseSum) {
        $deltaObj = Format-DeltaTable -Base $baseSum -Cand $candSum
        Write-Host $deltaObj.ConsoleText
    }

    if ($OutMarkdown -or $SaveReport) {
        $targetMd = if ($OutMarkdown) {
            $OutMarkdown
        } else {
            $logParent = Split-Path -Parent $candState.SourcePath
            $stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
            Join-Path $logParent "bench-$stamp.md"
        }
        $mdParent = Split-Path -Parent $targetMd
        if ($mdParent -and -not (Test-Path -LiteralPath $mdParent)) {
            New-Item -ItemType Directory -Path $mdParent -Force | Out-Null
        }
        $mdBody = Build-MarkdownReport -Primary $candSum -Baseline $baseSum -DeltaObj $deltaObj
        [System.IO.File]::WriteAllText($targetMd, $mdBody, [System.Text.UTF8Encoding]::new($false))
        Write-Host ""
        Write-Host "  Saved Markdown benchmark report: $targetMd" -ForegroundColor Green
    }
    exit 0
}

# ==============================================================================
# MODE 2: LIVE 60-SECOND IN-WORLD 3D CAPTURE (Auto-Attach or Fresh Launch)
# ==============================================================================
$EffectiveRoot = Resolve-KestrelRuntimeRoot -ExplicitRoot $RuntimeRoot
$LogsDir       = Join-Path $EffectiveRoot 'logs'
New-Item -ItemType Directory -Path $LogsDir -Force | Out-Null

$TargetIntervals = [Math]::Max(1, [int][Math]::Ceiling($DurationSec / 5.0))
$runningProcs    = @(Get-Process -Name 'kestrel-next' -ErrorAction SilentlyContinue)
$isAttached      = $false
$launchedHelper  = $null
$LiveLogPath     = ''

if ($runningProcs.Count -gt 0 -and -not $ForceNewLaunch) {
    $isAttached = $true
    $newestLog = Get-ChildItem -LiteralPath $LogsDir -Filter '*.log' -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -notmatch '^(stdout|dryrun)-' } |
        Sort-Object LastWriteTime -Descending |
        Select-Object -First 1
    if (-not $newestLog) {
        throw "kestrel-next is running, but no active gameplay log was found in: $LogsDir"
    }
    $LiveLogPath = $newestLog.FullName
    Write-Host ""
    Write-Host "  [Live Benchmark] Attached to running kestrel-next (PID $($runningProcs[0].Id)) — game stays open!" -ForegroundColor Cyan
    Write-Host "  [Live Benchmark] Tailing active log : $LiveLogPath" -ForegroundColor Cyan
    Write-Host "  [Live Benchmark] Target 3D capture  : $TargetIntervals intervals (~$($TargetIntervals * 5)s with draws >= $MinDraws/frame)" -ForegroundColor Cyan
    Write-Host ""
} else {
    if ($AttachRunning) {
        throw "No running kestrel-next process found to attach to (-AttachRunning was specified)."
    }
    if ($runningProcs.Count -gt 0 -and $ForceNewLaunch) {
        throw "kestrel-next is already running (PID $($runningProcs[0].Id)). Close it first or omit -ForceNewLaunch to attach live."
    }

    # Locate start-kestrel-next.ps1
    $launcherCandidates = @(
        (Join-Path $PSScriptRoot 'start-kestrel-next.ps1'),
        (Join-Path $EffectiveRoot 'start-kestrel-next.ps1'),
        (Join-Path $EffectiveRoot 'scripts\start-kestrel-next.ps1')
    )
    $LauncherPath = $launcherCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $LauncherPath) {
        throw "Could not locate start-kestrel-next.ps1 near '$PSScriptRoot' or '$EffectiveRoot'."
    }

    $launchArgs = [System.Collections.Generic.List[string]]::new()
    $launchArgs.Add('-NoProfile')
    $launchArgs.Add('-ExecutionPolicy')
    $launchArgs.Add('Bypass')
    $launchArgs.Add('-File')
    $launchArgs.Add(('"' + $LauncherPath + '"'))
    $launchArgs.Add('-Classic')
    $launchArgs.Add('-NoStoryTools')
    if (-not $NoProfileCpu) {
        $launchArgs.Add('-ProfileCpu')
    }
    if ($ProfileGpu) {
        $launchArgs.Add('-ProfileGpu')
    }
    if ($GameDir) {
        $launchArgs.Add('-GameDir')
        $launchArgs.Add(('"' + $GameDir + '"'))
    }
    if ($Console) {
        $launchArgs.Add('-Console')
        $launchArgs.Add($Console)
    }
    if ($FastList -ne '') {
        $launchArgs.Add('-FastList')
        $launchArgs.Add($FastList)
    }
    if ($BarrierCoalesce -ne '') {
        $launchArgs.Add('-BarrierCoalesce')
        $launchArgs.Add($BarrierCoalesce)
    }

    $launchStart = Get-Date
    Write-Host ""
    Write-Host "  [Live Benchmark] Launching Kestrel-Next via $LauncherPath ..." -ForegroundColor Cyan
    $launchedHelper = Start-Process -FilePath 'powershell.exe' `
        -ArgumentList ($launchArgs -join ' ') `
        -WorkingDirectory $EffectiveRoot `
        -NoNewWindow -PassThru

    $waitLogDeadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $waitLogDeadline) {
        $candidateLog = Get-ChildItem -LiteralPath $LogsDir -Filter 'play-*.log' -File -ErrorAction SilentlyContinue |
            Where-Object { $_.LastWriteTime -ge $launchStart.AddSeconds(-2) } |
            Sort-Object LastWriteTime -Descending |
            Select-Object -First 1
        if ($candidateLog) {
            $LiveLogPath = $candidateLog.FullName
            break
        }
        if ($launchedHelper.HasExited) {
            throw "Launcher exited early with code $($launchedHelper.ExitCode) before creating a gameplay log."
        }
        Start-Sleep -Milliseconds 300
    }
    if (-not $LiveLogPath) {
        throw "Timed out waiting for play-*.log in $LogsDir."
    }
    Write-Host "  [Live Benchmark] Capturing live log : $LiveLogPath" -ForegroundColor Cyan
    Write-Host "  [Live Benchmark] Waiting for 3D world (draws >= $MinDraws/frame), then recording $TargetIntervals intervals (~$($TargetIntervals * 5)s)..." -ForegroundColor Cyan
    Write-Host ""
}

$liveWarmupSkip = if ($WarmupWasExplicit) {
    $SkipWarmupIntervals
} elseif ($isAttached) {
    0
} else {
    $SkipWarmupIntervals
}

$liveState = New-ParserState -SourcePath $LiveLogPath
$fs = [System.IO.FileStream]::new(
    $LiveLogPath,
    [System.IO.FileMode]::Open,
    [System.IO.FileAccess]::Read,
    [System.IO.FileShare]::ReadWrite
)

$capturedInWorld = 0
$warmupSeen      = 0
$deadline        = (Get-Date).AddSeconds($TimeoutSec)

try {
    $sr = [System.IO.StreamReader]::new($fs, [System.Text.Encoding]::UTF8, $true)
    try {
        if ($isAttached) {
            # Pre-scan startup lines for GPU/Resolution/Recomp header metadata, then reset interval list and seek to live tail
            $headerLimit = [Math]::Min($fs.Length, 262144L)
            while ($fs.Position -lt $headerLimit -and $null -ne ($hdrLine = $sr.ReadLine())) {
                $null = Step-ParserLine -State $liveState -RawLine $hdrLine
            }
            $liveState.Intervals.Clear()
            $liveState.PendingPacing = $null
            $liveState.LastInterval  = $null
            $null = $fs.Seek(0, [System.IO.SeekOrigin]::End)
            $sr.DiscardBufferedData()
        }

        while ((Get-Date) -lt $deadline) {
            $line = $sr.ReadLine()
            if ($null -ne $line) {
                $iv = Step-ParserLine -State $liveState -RawLine $line
                if ($null -ne $iv) {
                    if ($iv.Draws -lt $MinDraws) {
                        Write-Host ("    [Menu/Loading Skip] {0,6:0.0} fps | {1,5:0} draws/f (< {2} min draws)" -f $iv.Fps, $iv.Draws, $MinDraws) -ForegroundColor DarkGray
                    } elseif ($warmupSeen -lt $liveWarmupSkip) {
                        $warmupSeen++
                        Write-Host ("    [3D Warmup {0}/{1}]     {2,6:0.0} fps | {3,5:0.0} ms/f | {4,5:0} draws/f" -f $warmupSeen, $liveWarmupSkip, $iv.Fps, $iv.Ms, $iv.Draws) -ForegroundColor Yellow
                    } else {
                        $capturedInWorld++
                        $recInfo = if ($iv.HasRec) { " | rec $($iv.RecMs.ToString('0.0', $Inv)) ms" } else { '' }
                        Write-Host ("    [3D Capture {0,2}/{1,2}]  {2,6:0.0} fps | {3,5:0.0} ms/f{4} | prep {5} ms | gpu {6} ms | {7,5:0} draws/f" -f `
                            $capturedInWorld, $TargetIntervals, $iv.Fps, $iv.Ms, $recInfo, `
                            $iv.PrepMs.ToString('0.0', $Inv), $iv.GpuMs.ToString('0.0', $Inv), $iv.Draws) -ForegroundColor Green

                        if ($capturedInWorld -ge $TargetIntervals) {
                            # Wait briefly to drain trailing threadcpu / KN_THREAD_SAMPLE / shadow::memory_line lines for this interval
                            Start-Sleep -Milliseconds 300
                            while ($null -ne ($trail = $sr.ReadLine())) {
                                $null = Step-ParserLine -State $liveState -RawLine $trail
                            }
                            break
                        }
                    }
                }
                continue
            }

            $alive = @(Get-Process -Name 'kestrel-next' -ErrorAction SilentlyContinue)
            if ($alive.Count -eq 0 -and ($null -eq $launchedHelper -or $launchedHelper.HasExited)) {
                Write-Host "  [Live Benchmark] kestrel-next exited before full duration completed ($capturedInWorld/$TargetIntervals intervals captured)." -ForegroundColor Yellow
                break
            }
            Start-Sleep -Milliseconds 250
        }
    } finally {
        $sr.Dispose()
    }
} finally {
    $fs.Dispose()
}

if ($AutoClose) {
    $toStop = @(Get-Process -Name 'kestrel-next' -ErrorAction SilentlyContinue)
    if ($toStop.Count -gt 0) {
        Write-Host ""
        Write-Host "  [Live Benchmark] -AutoClose active: closing kestrel-next..." -ForegroundColor Cyan
        foreach ($p in $toStop) {
            try { $null = $p.CloseMainWindow() } catch {}
        }
        Start-Sleep -Seconds 2
        $stillAlive = @(Get-Process -Name 'kestrel-next' -ErrorAction SilentlyContinue)
        foreach ($p in $stillAlive) {
            try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
        }
    }
}

$liveLabel = if ($Label) {
    $Label
} elseif ($FastList -ne '') {
    "Live (KN_FAST_LIST=$FastList)"
} else {
    'Live Capture'
}

$liveSum = Build-BenchmarkSummary `
    -State $liveState `
    -RunLabel $liveLabel `
    -MinDrawsThreshold $MinDraws `
    -WarmupSkip $liveWarmupSkip `
    -WarmupExplicit $true `
    -WindowCap $TargetIntervals `
    -TakeFromEnd $false

$baseSum  = $null
$deltaObj = $null
Write-Host ""
if ($BaselineLog) {
    $baseState = Read-LogFileShared -Path $BaselineLog
    $baseWindow = if ($WindowIntervals -gt 0) { $WindowIntervals } else { $TargetIntervals }
    $baseSum   = Build-BenchmarkSummary `
        -State $baseState `
        -RunLabel $BaselineLabel `
        -MinDrawsThreshold $MinDraws `
        -WarmupSkip $SkipWarmupIntervals `
        -WarmupExplicit $WarmupWasExplicit `
        -WindowCap $baseWindow `
        -TakeFromEnd ([bool]$FromEnd)
    Write-Host (Format-SingleReport -S $baseSum)
    Write-Host ""
}

Write-Host (Format-SingleReport -S $liveSum)
if ($null -ne $baseSum) {
    $deltaObj = Format-DeltaTable -Base $baseSum -Cand $liveSum
    Write-Host $deltaObj.ConsoleText
}

if (-not $NoSaveReport) {
    $stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
    $reportPath = if ($OutMarkdown) { $OutMarkdown } else { Join-Path $LogsDir "bench-$stamp.md" }
    $reportDir  = Split-Path -Parent $reportPath
    if ($reportDir -and -not (Test-Path -LiteralPath $reportDir)) {
        New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
    }
    $mdContent = Build-MarkdownReport -Primary $liveSum -Baseline $baseSum -DeltaObj $deltaObj
    [System.IO.File]::WriteAllText($reportPath, $mdContent, [System.Text.UTF8Encoding]::new($false))
    Write-Host ""
    Write-Host "  Saved Markdown benchmark report: $reportPath" -ForegroundColor Green
}
