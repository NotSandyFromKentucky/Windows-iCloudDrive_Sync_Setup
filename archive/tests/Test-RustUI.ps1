#requires -Version 5.1
param([Parameter(Mandatory)][string]$WorkerPath,[string]$BackendWorkerPath,[ValidateSet(96,144,192)][int[]]$Dpi=@(96,144,192),[switch]$RunNativeIntegration,[switch]$NoHiddenDesktop)
$ErrorActionPreference='Stop'
& (Join-Path $PSScriptRoot 'Test-RustUIParity.ps1') -WorkerPath $WorkerPath -BackendWorkerPath $BackendWorkerPath -Dpi $Dpi -RunNativeIntegration:$RunNativeIntegration.IsPresent -NoHiddenDesktop:$NoHiddenDesktop.IsPresent
