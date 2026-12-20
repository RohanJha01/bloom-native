param(
    [Parameter(Mandatory = $false)]
    [string]$Agent = "antigravity",

    [Parameter(Mandatory = $false)]
    [string]$State = "thinking",

    [Parameter(Mandatory = $false)]
    [string]$Title = "",

    [Parameter(Mandatory = $false)]
    [string]$Message = ""
)

$body = @{
    agent   = $Agent
    state   = $State
    title   = $Title
    message = $Message
} | ConvertTo-Json -Compress

try {
    Invoke-RestMethod -Uri "http://127.0.0.1:47832/agent" `
        -Method Post `
        -ContentType "application/json" `
        -Body $body `
        -TimeoutSec 1 | Out-Null
} catch {
    # Bloom isn't running — fail silently
}
