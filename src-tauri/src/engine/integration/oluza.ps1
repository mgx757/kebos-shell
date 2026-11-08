# OLUZA Shell integration for Windows PowerShell 5.1 and PowerShell 7.
# Marks prompts and commands with OSC 133 so tabs can show a command's status.
# Dot-sourced after the user's profile. It prints nothing visible: the prompt
# looks exactly as the profile made it. The app rewrites this file; edits are lost.
if (-not $global:oluzaIntegration) {
    $global:oluzaIntegration = $true
    $global:oluzaUserPrompt = $function:prompt
    $global:oluzaErrorBefore = $null

    function global:prompt {
        # First, before anything else changes $?.
        $ok = $?
        $code = 0
        if (-not $ok) {
            $code = 1
            $newError = $Error.Count -gt 0 -and -not [object]::ReferenceEquals($Error[0], $global:oluzaErrorBefore)
            if (-not $newError -and $global:LASTEXITCODE -is [int] -and $global:LASTEXITCODE -ne 0) {
                $code = $global:LASTEXITCODE
            }
        }
        $e = [char]27
        $bel = [char]7
        [Console]::Write("$e]133;D;$code$bel$e]133;A$bel")
        $text = & $global:oluzaUserPrompt
        "$text$e]133;B$bel"
    }

    if (-not (Test-Path Function:\PSConsoleHostReadLine)) {
        Import-Module PSReadLine -ErrorAction Ignore
    }
    if (Test-Path Function:\PSConsoleHostReadLine) {
        $global:oluzaReadLine = $function:PSConsoleHostReadLine
        function global:PSConsoleHostReadLine {
            $line = & $global:oluzaReadLine
            if ("$line".Trim()) {
                $global:oluzaErrorBefore = if ($Error.Count -gt 0) { $Error[0] } else { $null }
                [Console]::Write("$([char]27)]133;C$([char]7)")
            }
            $line
        }
    }
}
