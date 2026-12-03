# Run only the disposable QA executable on a separate Windows desktop.
$ScriptFile=Join-Path $PSScriptRoot 'render.ps1'
$work=(Resolve-Path (Join-Path $PSScriptRoot '../../.tmp/hidden-surface-review')).Path
$ErrorActionPreference='Stop'
Add-Type @"
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class IsolatedDesktop {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]
 struct Startup {public int Size; public string Reserved,Desktop,Title;public int X,Y,XSize,YSize,XChars,YChars,Fill,Flags;public short Show,ReservedSize;public IntPtr More,StdIn,StdOut,StdErr;}
 [StructLayout(LayoutKind.Sequential)] struct Proc {public IntPtr Process,Thread;public uint Pid,Tid;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateDesktop(string name,string device,IntPtr devmode,uint flags,uint access,IntPtr attrs);
 [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr d);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcess(string app,System.Text.StringBuilder cmd,IntPtr pa,IntPtr ta,bool inherit,uint flags,IntPtr env,string dir,ref Startup startup,out Proc proc);
 [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h,uint ms);
 [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
 [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr h,out uint code);
 public static uint Run(string exe,string cmd,string dir) {
  string name="MoonTVReview-"+Guid.NewGuid().ToString("N");
  IntPtr desktop=CreateDesktop(name,null,IntPtr.Zero,0,0x01ff,IntPtr.Zero);
  if(desktop==IntPtr.Zero) throw new Win32Exception();
  try {
   var si=new Startup{Size=Marshal.SizeOf(typeof(Startup)),Desktop=name};
   Proc p;
   if(!CreateProcess(exe,new System.Text.StringBuilder(cmd),IntPtr.Zero,IntPtr.Zero,false,0x08000000,IntPtr.Zero,dir,ref si,out p))throw new Win32Exception();
   try{ WaitForSingleObject(p.Process,0xffffffff); uint code; GetExitCodeProcess(p.Process,out code); return code; }
   finally{CloseHandle(p.Thread);CloseHandle(p.Process);}
  } finally{CloseDesktop(desktop);}
 }
}
"@
$psExe=Join-Path $PSHOME 'powershell.exe'
$scriptPath=(Resolve-Path -LiteralPath $ScriptFile).Path
$id=[guid]::NewGuid().ToString("N")
$log=Join-Path $work "$id.log"
$runner=Join-Path $work "$id.ps1"
$content = '$ErrorActionPreference="Stop"; try {{ & "{0}" *> "{1}"; exit 0 }} catch {{ $_ | Out-File -Encoding UTF8 -Append "{1}"; exit 1 }}' -f $scriptPath,$log
[IO.File]::WriteAllText($runner,$content,(New-Object Text.UTF8Encoding($true)))
$cmd='"'+$psExe+'" -NoProfile -ExecutionPolicy Bypass -File "'+$runner+'"'
$result=[IsolatedDesktop]::Run($psExe,$cmd,(Get-Location).Path)
if(Test-Path -LiteralPath $log){Get-Content -Encoding UTF8 $log}
exit $result
