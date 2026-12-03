$ErrorActionPreference='Stop'
$a=(Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$b="$a/.tmp/hidden-surface-review"
$run=New-Item -ItemType Directory -Path "$b/run-$([guid]::NewGuid().ToString('N'))"
$env:LOCALAPPDATA=$run.FullName
$env:APPDATA=$run.FullName
$env:MOONTV_DATA_DIR=$run.FullName
$env:MOONTV_MEDIA_DIR="$a/media"
$env:MOONTV_QA_OUTPUT=$run.FullName
$env:MOONTV_LOG="$run/app.log"
[IO.File]::WriteAllText("$run/fixture.srt","1`n00:00:00,000 --> 00:00:03,000`n第一段 · 开始`n`n2`n00:00:03,000 --> 00:00:10,000`n第二段 · 暂停跳转`n",[Text.UTF8Encoding]::new($true))
$exe=(Resolve-Path "$a/target/debug/moontv-qa-frame.exe").Path
$p=Start-Process -FilePath $exe -ArgumentList '--appearance-trial' -WorkingDirectory $run.FullName -WindowStyle Hidden -PassThru
try {
 if(!$p.WaitForExit(160000)){throw 'review capture timed out'}
 if($p.ExitCode -ne 0 -or !(Test-Path "$run/complete.txt")){throw "isolated render failed $($p.ExitCode)"}
 Get-ChildItem "$run/*.png" | select Name,Length
}finally{if(!$p.HasExited -and $p.Path -eq $exe){$p.Kill()}}