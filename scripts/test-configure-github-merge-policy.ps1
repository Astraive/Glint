#requires -Version 7.0
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

# Test the offline plan and AST-loaded functions with an in-memory GitHub CLI.
# The production script is never invoked in online or Apply mode.
$configureScript = Join-Path $PSScriptRoot 'configure-github.ps1'
$reportPath = Join-Path ([IO.Path]::GetTempPath()) "glint-merge-policy-$([Guid]::NewGuid()).json"
try {
    & ([Environment]::ProcessPath) -NoLogo -NoProfile -File $configureScript -ReportPath $reportPath -GhCommand impossible-cli-for-offline-plan
    if ($LASTEXITCODE -ne 0) { throw 'The offline plan failed.' }
    $report = Get-Content -LiteralPath $reportPath -Raw | ConvertFrom-Json -AsHashtable
    $repoPlans = @($report.operations | Where-Object { $_.name -eq 'repository:settings' })
    if ($report.mutation_attempted -or $repoPlans.Count -ne 2) { throw 'Expected an offline plan for both repositories with no mutations.' }
    foreach ($op in $repoPlans) {
        if (-not $op.desired.allow_merge_commit -or $op.desired.allow_squash_merge -or $op.desired.allow_rebase_merge) {
            throw "Offline plan must require merge commits only for $($op.target)."
        }
    }
} finally {
    if (Test-Path -LiteralPath $reportPath) { Remove-Item -LiteralPath $reportPath }
}

$tokens = $null; $parseErrors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($configureScript, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count) { throw "PowerShell parse failed: $($parseErrors -join '; ')" }
foreach ($fn in $ast.FindAll({ $args[0] -is [Management.Automation.Language.FunctionDefinitionAst] }, $false)) {
    . ([scriptblock]::Create($fn.Extent.Text))
}

$script:RepoSlug = 'fixture/glint'
$script:LibrarySlug = 'fixture/glint-library'
$script:Operations = [Collections.Generic.List[object]]::new()
$script:Failures = [Collections.Generic.List[string]]::new()
$script:PendingManual = [Collections.Generic.List[string]]::new()
$script:Requests = [Collections.Generic.List[object]]::new()
$script:DelayMilliseconds = 0
$Apply = $true
$VerifyOnly = $false
$ConfigureBranchProtection = $true
$RequiredCheck = @('Repository quality')

function Reset-Fixture {
    $script:Failures.Clear(); $script:Operations.Clear(); $script:Requests.Clear()
    $script:PendingManual.Clear()
    $script:Repo = @{
        private=$false; description='Fixture'; has_discussions=$true; allow_merge_commit=$false
        allow_squash_merge=$true; allow_rebase_merge=$false; delete_branch_on_merge=$true
        allow_forking=$true; web_commit_signoff_required=$false; has_issues=$true; node_id='TEST_REPO'
    }
    $script:Classic = $null
    $script:Effective = @{
        $script:RepoSlug = '[]'
        $script:LibrarySlug = '[]'
    }
    $script:ClassicError = 'gh: Branch not protected (HTTP 404)'
    $script:RepositoryPatchError = $null
    $script:EffectivePageTwo = $null
}

function Invoke-Gh([string[]] $Arguments, [string] $InputText = '') {
    $method = $Arguments[2]; $path = $Arguments[3]
    $body = if ($InputText) { ConvertFrom-Json -InputObject $InputText -AsHashtable }
    [void]$script:Requests.Add(@{method=$method; path=$path; body=$body})
    if ($method -eq 'GET' -and $path -eq "repos/$script:RepoSlug") {
        if ($guardOnly) { throw 'Repository configuration started before compatibility was established.' }
        return Json $script:Repo
    }
    if ($method -eq 'PATCH' -and $path -eq "repos/$script:RepoSlug") {
        if ($script:RepositoryPatchError) { throw $script:RepositoryPatchError }
        foreach ($key in $body.Keys) { $script:Repo[$key] = $body[$key] }
        return Json $script:Repo
    }
    if ($path -like 'repos/*/rules/branches/main*' -and $method -eq 'GET') {
        $slug = $path.Split('/')[1..2] -join '/'
        if ($slug -eq $script:LibrarySlug -and $path.EndsWith('&page=2') -and $null -ne $script:EffectivePageTwo) { return $script:EffectivePageTwo }
        return $script:Effective[$slug]
    }
    if ($path -like 'repos/*/branches/main/protection') {
        if ($method -eq 'GET') {
            if ($null -eq $script:Classic) { throw $script:ClassicError }
            return Json $script:Classic
        }
        if ($method -eq 'PUT') {
            $script:Classic = @{
                required_status_checks=$body.required_status_checks
                required_pull_request_reviews=$body.required_pull_request_reviews
                enforce_admins=@{enabled=$body.enforce_admins}
                allow_force_pushes=@{enabled=$body.allow_force_pushes}
                allow_deletions=@{enabled=$body.allow_deletions}
                required_conversation_resolution=@{enabled=$body.required_conversation_resolution}
                required_linear_history=@{enabled=$body.required_linear_history}
            }
            return '{}'
        }
    }
    if ($method -eq 'GET' -and $path -like '*/topics') { return '{"names":[]}' }
    if ($method -eq 'GET' -and $path -like '*/actions/permissions/workflow') { return '{"default_workflow_permissions":"read","can_approve_pull_request_reviews":false}' }
    throw "Unexpected GitHub CLI call in test: $method $path"
}

function Get-SecurityEnabled { return $true }
function Graph { return @{node=@{discussionCategories=@{nodes=@(@{name='Announcements'},@{name='General'},@{name='Ideas'},@{name='Q&A'})}}} }
function Get-Writes { $script:Requests | Where-Object { $_.method -ne 'GET' } }
function Assert-Throws([scriptblock] $Action, [string] $Pattern) {
    $caught = $null
    try { & $Action } catch { $caught = $_.Exception.Message }
    Assert ($caught -match $Pattern) "Expected error matching '$Pattern'; got '$caught'."
}

Reset-Fixture
Set-RepositorySettings $script:RepoSlug 'Fixture' @()
$writes = @(Get-Writes)
Assert ($writes.Count -eq 1 -and $writes[0].method -eq 'PATCH') 'Expected only one repository settings PATCH.'
Assert ($writes[0].body.allow_merge_commit -and -not $writes[0].body.allow_squash_merge -and -not $writes[0].body.allow_rebase_merge) 'PATCH did not preserve normal-merge-only policy.'
Assert ($script:Operations[0].state -eq 'verified' -and $script:Failures.Count -eq 0) 'Repository settings did not verify via refetch.'
$script:Requests.Clear()
Set-RepositorySettings $script:RepoSlug 'Fixture' @()
Assert (@(Get-Writes).Count -eq 0) 'Aligned repository settings must be idempotent.'

Reset-Fixture
Assert-Throws { Invoke-Api 'PATCH' "repos/$script:RepoSlug" @{allow_merge_commit=$false;allow_squash_merge=$true;allow_rebase_merge=$false} } 'merge commits only'
Assert (@(Get-Writes).Count -eq 0) 'The request allowlist must block an old squash-only PATCH.'
$script:RepositoryPatchError = 'Fixture PATCH rejected'
Assert-Throws { Set-RepositorySettings $script:RepoSlug 'Fixture' @() } 'stopping before other changes'
Assert (@(Get-Writes).Count -eq 1 -and $script:Requests[-1].method -eq 'PATCH') 'Failed repository update must stop before other mutations.'

Reset-Fixture
Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug)
Assert (@(Get-Writes).Count -eq 0 -and $script:Requests.Count -eq 4) 'Both repositories need a read-only compatibility check before any apply operation.'
$script:Effective[$script:LibrarySlug] = '[{"type":"required_linear_history","ruleset_id":1}]'
Assert-Throws { Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug) } 'linear history'
Assert (@(Get-Writes).Count -eq 0) 'Effective linear-history rule must stop Apply before writes to either repository.'
$script:Effective[$script:LibrarySlug] = Json @(1..100 | ForEach-Object { @{type='deletion';ruleset_id=$_} })
$script:EffectivePageTwo = '[{"type":"required_linear_history","ruleset_id":101}]'
Assert-Throws { Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug) } 'linear history'
Assert ($script:Requests[-1].path.EndsWith('&page=2') -and @(Get-Writes).Count -eq 0) 'Later rules pages must also prohibit a conflicting Apply.'
$script:Effective[$script:LibrarySlug] = '[]'
$script:Classic = @{required_linear_history=@{enabled=$true}}
Assert-Throws { Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug) } 'linear history'
Assert (@(Get-Writes).Count -eq 0) 'Classic linear history must stop Apply before writes.'
$script:Classic = $null
$script:Effective[$script:LibrarySlug] = '{}'
Assert-Throws { Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug) } 'rules'
$script:ClassicError = 'gh: Not Found (HTTP 404)'
Assert-Throws { Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug) } 'Not Found'
Assert (@(Get-Writes).Count -eq 0) 'Indeterminate protections must not trigger writes.'

# Run the actual online-mode entry block with the same isolated CLI. A blocker
# under the second repository must stop before repository configuration begins.
$topLevelTry = $ast.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.TryStatementAst] } | Select-Object -First 1
$modeSelection = $topLevelTry.Body.Statements | Where-Object { $_ -is [Management.Automation.Language.IfStatementAst] -and $_.Clauses[0].Item1.Extent.Text -eq '-not $Apply -and -not $VerifyOnly' } | Select-Object -First 1
$onlineMode = [scriptblock]::Create(($modeSelection.ElseClause.Statements | ForEach-Object { $_.Extent.Text }) -join [Environment]::NewLine)
$repoDefinitions = @(@{slug=$script:RepoSlug}, @{slug=$script:LibrarySlug})
$guardOnly = $true

Reset-Fixture
$script:Effective[$script:LibrarySlug] = '[{"type":"pull_request","parameters":{"allowed_merge_methods":["squash","rebase"]}}]'
Assert-Throws $onlineMode 'pull request rule.*does not allow merge commits'
Assert (@(Get-Writes).Count -eq 0 -and $script:Requests.Count -eq 4) 'Second repository pull request merge policy must stop Apply before any repository writes.'

foreach ($methods in @('null', '"merge"', '[]', '["merge",null]', '["merge","unknown"]')) {
    Reset-Fixture
    $script:Effective[$script:LibrarySlug] = '[{"type":"pull_request","parameters":{"allowed_merge_methods":' + $methods + '}}]'
    Assert-Throws $onlineMode 'malformed allowed_merge_methods'
    Assert (@(Get-Writes).Count -eq 0) 'Malformed pull request methods must stop Apply before writes.'
}
Reset-Fixture
$script:Effective[$script:LibrarySlug] = '[{"type":"pull_request","parameters":"invalid"}]'
Assert-Throws $onlineMode 'malformed pull request rule parameters'
Assert (@(Get-Writes).Count -eq 0) 'Malformed pull request rule parameters must stop Apply before writes.'

foreach ($method in @('SQUASH','REBASE')) {
    Reset-Fixture
    $script:Effective[$script:LibrarySlug] = '[{"type":"merge_queue","parameters":{"merge_method":"' + $method + '"}}]'
    Assert-Throws $onlineMode 'merge queue.*must use MERGE'
    Assert (@(Get-Writes).Count -eq 0 -and $script:Requests.Count -eq 4) 'Second repository merge queue must stop Apply before any repository writes.'
}
foreach ($queue in @('{"type":"merge_queue"}', '{"type":"merge_queue","parameters":{}}', '{"type":"merge_queue","parameters":{"merge_method":null}}', '{"type":"merge_queue","parameters":{"merge_method":"unknown"}}')) {
    Reset-Fixture
    $script:Effective[$script:LibrarySlug] = '[' + $queue + ']'
    Assert-Throws $onlineMode 'malformed merge queue method'
    Assert (@(Get-Writes).Count -eq 0) 'Malformed merge queue method must stop Apply before writes.'
}
Reset-Fixture
$script:Effective[$script:LibrarySlug] = '[{"type":"merge_queue","parameters":{"merge_method":"SQUASH"}}]'
$Apply = $false
$VerifyOnly = $true
Assert-Throws $onlineMode 'merge queue.*must use MERGE'
Assert (@(Get-Writes).Count -eq 0 -and $script:Requests.Count -eq 4) 'VerifyOnly must report merge incompatibility using reads only.'
$Apply = $true
$VerifyOnly = $false

Reset-Fixture
$script:Effective[$script:LibrarySlug] = '[{"type":"pull_request"},{"type":"pull_request","parameters":{}},{"type":"pull_request","parameters":{"allowed_merge_methods":["merge","squash"]}},{"type":"merge_queue","parameters":{"merge_method":"MERGE"}}]'
Assert-MergeHistoryCompatible @($script:RepoSlug, $script:LibrarySlug)
Assert (@(Get-Writes).Count -eq 0) 'Compatible effective rules should pass without writes.'

Reset-Fixture
Set-BranchProtection $script:RepoSlug
$writes = @(Get-Writes)
Assert ($writes.Count -eq 1 -and $writes[0].method -eq 'PUT') 'Explicit opt-in should create a rule when none exists.'
$body = $writes[0].body
Assert ($body.required_linear_history -eq $false -and $body.required_status_checks.strict -and ('Repository quality' -in $body.required_status_checks.contexts) -and $body.enforce_admins -and $body.required_pull_request_reviews.dismiss_stale_reviews -and $body.required_conversation_resolution -and -not $body.allow_force_pushes -and -not $body.allow_deletions) 'New opt-in rule must support normal merges and keep protections.'
Assert ($script:Operations[0].state -eq 'verified' -and $script:Failures.Count -eq 0) 'New branch rule did not verify via refetch.'
$script:Requests.Clear()
Set-BranchProtection $script:RepoSlug
Assert (@(Get-Writes).Count -eq 0) 'Aligned branch rule must be idempotent.'

$script:Classic.required_pull_request_reviews.required_approving_review_count = 2
$script:Classic.required_pull_request_reviews.require_code_owner_reviews = $true
$script:Classic.required_status_checks.contexts += 'Required separate check'
$script:Classic.required_status_checks.checks = @(@{context='Required separate check';app_id=42})
$script:Requests.Clear()
Set-BranchProtection $script:RepoSlug
Assert (@(Get-Writes).Count -eq 0) 'Existing stronger reviews and app-scoped checks must never be replaced.'
$script:Classic.required_status_checks.contexts = @('Required separate check')
$script:Requests.Clear()
Assert-Throws { Set-BranchProtection $script:RepoSlug } 'existing branch protection'
Assert (@(Get-Writes).Count -eq 0) 'An incompatible existing rule must be referred for manual review, not overwritten.'

Reset-Fixture
$RequiredCheck = @()
Assert-Throws { Set-BranchProtection $script:RepoSlug } 'nonempty explicit'
Assert (@(Get-Writes).Count -eq 0) 'Empty check list must not permit a branch-protection write.'
$ConfigureBranchProtection = $false
Set-BranchProtection $script:RepoSlug
Assert ($script:Requests.Count -eq 0) 'Branch protection must remain opt-in.'
Write-Output 'GitHub merge-policy tests passed.'
