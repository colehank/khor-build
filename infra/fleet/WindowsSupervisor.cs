// SYSTEM owns the job. The restricted worker starts suspended and is assigned
// before its first instruction. No job handle is inherited by worker processes.
using System;
using System.Collections;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

public static class WindowsSupervisor
{
    const uint JOB_MEMORY = 0x200, KILL_CLOSE = 0x2000, PRIORITY = 0x20, ACTIVE = 8;
    const uint CREATE_SUSPENDED = 4, UNICODE_ENV = 0x400, NO_WINDOW = 0x08000000, EXTENDED = 0x80000;
    const uint BELOW_NORMAL = 0x4000;
    static JavaScriptSerializer Json = new JavaScriptSerializer();
    [StructLayout(LayoutKind.Sequential)] public struct Luid { public uint Low; public int High; }
    [StructLayout(LayoutKind.Sequential)] public struct LuidAttribute { public Luid Id; public uint Attributes; }
    [StructLayout(LayoutKind.Sequential)] struct Privilege { public uint Count; public Luid Id; public uint Attributes; }
    [StructLayout(LayoutKind.Sequential)] public struct BasicLimit
    { public long ProcessTime, JobTime; public uint Flags; public UIntPtr MinWs, MaxWs; public uint ActiveProcesses; public UIntPtr Affinity; public uint PriorityClass, SchedulingClass; }
    [StructLayout(LayoutKind.Sequential)] public struct IoCounters
    { public ulong ReadOps, WriteOps, OtherOps, ReadBytes, WriteBytes, OtherBytes; }
    [StructLayout(LayoutKind.Sequential)] public struct ExtendedLimit
    { public BasicLimit Basic; public IoCounters Io; public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory; }
    [StructLayout(LayoutKind.Sequential)] public struct CpuRate { public uint Flags, Rate; }
    [StructLayout(LayoutKind.Sequential)] struct SecurityAttributes { public int Length; public IntPtr Descriptor; [MarshalAs(UnmanagedType.Bool)] public bool Inherit; }
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct StartupInfo
    { public int Size; public string Reserved, Desktop, Title; public int X,Y,XSize,YSize,XCount,YCount,Fill; public uint Flags; public short Show,ReservedSize; public IntPtr ReservedBytes,Input,Output,Error; }
    [StructLayout(LayoutKind.Sequential)] struct StartupInfoEx { public StartupInfo Info; public IntPtr Attributes; }
    [StructLayout(LayoutKind.Sequential)] struct ProcessInfo { public IntPtr Process, Thread; public uint Pid,Tid; }
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct ProfileInfo
    { public int Size,Flags; public string UserName,ProfilePath,DefaultPath,ServerName,PolicyPath; public IntPtr Profile; }
    [StructLayout(LayoutKind.Sequential)] struct LsaAttributes { public uint Length; public IntPtr Root,ObjectName; public uint Attributes; public IntPtr Descriptor,Qos; }
    [StructLayout(LayoutKind.Sequential)] struct LsaString { public ushort Length,Maximum; public IntPtr Buffer; }
    [DllImport("kernel32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern IntPtr CreateJobObject(IntPtr attrs,string name);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool SetInformationJobObject(IntPtr job,int kind,IntPtr data,uint size);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool QueryInformationJobObject(IntPtr job,int kind,IntPtr data,uint size,IntPtr returned);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool TerminateJobObject(IntPtr job,uint code);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool IsProcessInJob(IntPtr process,IntPtr job,out bool inside);
    [DllImport("kernel32.dll")] static extern uint GetActiveProcessorCount(ushort group);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll",SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr process,uint milliseconds);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr process,out uint code);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool TerminateProcess(IntPtr process,uint code);
    [DllImport("kernel32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool CreateProcess(string app,StringBuilder command,IntPtr pa,IntPtr ta,bool inherit,uint flags,IntPtr env,string cwd,ref StartupInfo startup,out ProcessInfo child);
    [DllImport("kernel32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool GetDiskFreeSpaceEx(string path,out ulong available,out ulong total,out ulong free);
    [DllImport("kernel32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern IntPtr CreateFile(string path,uint access,uint share,ref SecurityAttributes attrs,uint mode,uint flags,IntPtr template);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool InitializeProcThreadAttributeList(IntPtr list,int count,uint flags,ref IntPtr size);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool UpdateProcThreadAttribute(IntPtr list,uint flags,IntPtr attribute,IntPtr value,IntPtr size,IntPtr previous,IntPtr returned);
    [DllImport("kernel32.dll")] static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("advapi32.dll",SetLastError=true)] static extern bool OpenProcessToken(IntPtr process,uint rights,out IntPtr token);
    [DllImport("advapi32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool LookupPrivilegeValue(string system,string name,out Luid id);
    [DllImport("advapi32.dll",SetLastError=true)] static extern bool AdjustTokenPrivileges(IntPtr token,bool all,ref Privilege state,uint length,IntPtr previous,IntPtr returned);
    [DllImport("advapi32.dll",SetLastError=true)] static extern bool GetTokenInformation(IntPtr token,int kind,IntPtr data,uint size,out uint needed);
    [DllImport("advapi32.dll",SetLastError=true)] static extern bool CreateRestrictedToken(IntPtr token,uint flags,uint disableCount,IntPtr disable,uint deleteCount,[In] LuidAttribute[] deleted,uint restrictCount,IntPtr restricted,out IntPtr result);
    [DllImport("advapi32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool LogonUser(string user,string domain,string password,int type,int provider,out IntPtr token);
    [DllImport("advapi32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool CreateProcessAsUser(IntPtr token,string app,StringBuilder command,IntPtr processAttrs,IntPtr threadAttrs,bool inherit,uint flags,IntPtr env,string cwd,ref StartupInfoEx startup,out ProcessInfo process);
    [DllImport("userenv.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool LoadUserProfile(IntPtr token,ref ProfileInfo profile);
    [DllImport("userenv.dll",SetLastError=true)] static extern bool UnloadUserProfile(IntPtr token,IntPtr profile);
    [DllImport("userenv.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool GetUserProfileDirectory(IntPtr token,StringBuilder path,ref uint length);
    [DllImport("advapi32.dll")] static extern uint LsaOpenPolicy(IntPtr system,ref LsaAttributes attrs,uint rights,out IntPtr policy);
    [DllImport("advapi32.dll")] static extern uint LsaAddAccountRights(IntPtr policy,byte[] sid,[In] LsaString[] rights,uint count);
    [DllImport("advapi32.dll")] static extern uint LsaClose(IntPtr handle);
    [DllImport("advapi32.dll")] static extern uint LsaNtStatusToWinError(uint status);

    static void Check(bool ok,string name) { if(!ok){int code=Marshal.GetLastWin32Error();throw new Win32Exception(code,name+" (Win32 "+code+")");} }
    static void SetJob<T>(IntPtr job,int kind,T value) where T:struct
    { int size=Marshal.SizeOf(typeof(T)); IntPtr p=Marshal.AllocHGlobal(size); try { Marshal.StructureToPtr(value,p,false); Check(SetInformationJobObject(job,kind,p,(uint)size),"SetJob "+kind); } finally { Marshal.FreeHGlobal(p); } }
    public static T QueryJob<T>(IntPtr job,int kind) where T:struct
    { int size=Marshal.SizeOf(typeof(T)); IntPtr p=Marshal.AllocHGlobal(size); try { Check(QueryInformationJobObject(job,kind,p,(uint)size,IntPtr.Zero),"QueryJob "+kind); return (T)Marshal.PtrToStructure(p,typeof(T)); } finally { Marshal.FreeHGlobal(p); } }
    static void EnablePrivilege(string name)
    { IntPtr token; Check(OpenProcessToken(GetCurrentProcess(),0x28,out token),"Open own token"); try { Luid id;Check(LookupPrivilegeValue(null,name,out id),"Lookup privilege");Privilege p=new Privilege { Count=1,Id=id,Attributes=2 };Check(AdjustTokenPrivileges(token,false,ref p,0,IntPtr.Zero,IntPtr.Zero),"Enable privilege");if(Marshal.GetLastWin32Error()==1300)throw new InvalidOperationException("Missing SYSTEM privilege "+name); } finally { CloseHandle(token); } }
    static IntPtr RestrictedToken(IntPtr token)
    { uint size;GetTokenInformation(token,3,IntPtr.Zero,0,out size);IntPtr p=Marshal.AllocHGlobal((int)size);try {Check(GetTokenInformation(token,3,p,size,out size),"Read worker privileges");int count=Marshal.ReadInt32(p);Luid keep;Check(LookupPrivilegeValue(null,"SeChangeNotifyPrivilege",out keep),"Lookup traverse privilege");List<LuidAttribute> remove=new List<LuidAttribute>();for(int i=0;i<count;i++){LuidAttribute item=(LuidAttribute)Marshal.PtrToStructure(IntPtr.Add(p,4+i*Marshal.SizeOf(typeof(LuidAttribute))),typeof(LuidAttribute));if(item.Id.Low!=keep.Low||item.Id.High!=keep.High)remove.Add(item);}IntPtr result;Check(CreateRestrictedToken(token,0,0,IntPtr.Zero,(uint)remove.Count,remove.ToArray(),0,IntPtr.Zero,out result),"Restrict worker token");return result;}finally{Marshal.FreeHGlobal(p);} }
    static void ServiceRights(string sid)
    { LsaAttributes attrs=new LsaAttributes();attrs.Length=(uint)Marshal.SizeOf(attrs);IntPtr policy;uint status=LsaOpenPolicy(IntPtr.Zero,ref attrs,0x810,out policy);if(status!=0)throw new Win32Exception((int)LsaNtStatusToWinError(status),"Open local service policy");string[] names={"SeServiceLogonRight","SeDenyBatchLogonRight","SeDenyInteractiveLogonRight","SeDenyRemoteInteractiveLogonRight","SeDenyNetworkLogonRight"};List<IntPtr> allocated=new List<IntPtr>();try{SecurityIdentifier identity=new SecurityIdentifier(sid);byte[] bytes=new byte[identity.BinaryLength];identity.GetBinaryForm(bytes,0);LsaString[] rights=new LsaString[names.Length];for(int i=0;i<names.Length;i++){IntPtr p=Marshal.StringToHGlobalUni(names[i]);allocated.Add(p);rights[i]=new LsaString {Length=(ushort)(names[i].Length*2),Maximum=(ushort)((names[i].Length+1)*2),Buffer=p};}status=LsaAddAccountRights(policy,bytes,rights,(uint)rights.Length);if(status!=0)throw new Win32Exception((int)LsaNtStatusToWinError(status),"Grant isolated service logon");}finally{foreach(IntPtr p in allocated)Marshal.FreeHGlobal(p);LsaClose(policy);} }
    static string Quote(string value)
    { StringBuilder b=new StringBuilder("\"");int slash=0;foreach(char c in value){if(c=='\\'){slash++;continue;}if(c=='\"'){b.Append('\\',slash*2+1);b.Append(c);}else{b.Append('\\',slash);b.Append(c);}slash=0;}b.Append('\\',slash*2);return b.Append('"').ToString(); }
    static Dictionary<string,object> Read(string path) {return Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));}
    static double Number(Dictionary<string,object> d,string key,double fallback) {return d.ContainsKey(key)?Convert.ToDouble(d[key]):fallback;}
    static void Atomic(string path,object data)
    {Directory.CreateDirectory(Path.GetDirectoryName(path));string temp=path+"."+Guid.NewGuid().ToString("N")+".tmp";File.WriteAllText(temp,Json.Serialize(data),new UTF8Encoding(false));try{for(int attempt=0;;attempt++){try{if(File.Exists(path))File.Replace(temp,path,null);else File.Move(temp,path);break;}catch(IOException){if(attempt==19)throw;System.Threading.Thread.Sleep(25);}catch(UnauthorizedAccessException){if(attempt==19)throw;System.Threading.Thread.Sleep(25);}}}finally{if(File.Exists(temp))File.Delete(temp);}}
    static IntPtr EnvironmentBlock(Dictionary<string,string> env)
    {return Marshal.StringToHGlobalUni(String.Join("\0",env.OrderBy(k=>k.Key,StringComparer.OrdinalIgnoreCase).Select(k=>k.Key+"="+k.Value))+"\0\0");}
    static ulong DirectoryBytes(string path)
    {if(!Directory.Exists(path))return 0;ulong bytes=0;foreach(string entry in Directory.EnumerateFileSystemEntries(path)){FileAttributes a=File.GetAttributes(entry);if((a&FileAttributes.ReparsePoint)!=0)continue;if((a&FileAttributes.Directory)!=0)bytes+=DirectoryBytes(entry);else bytes+=(ulong)new FileInfo(entry).Length;}return bytes;}
    static ulong StorageGuard(string root,Dictionary<string,object> bootstrap,Dictionary<string,object> policy)
    {string disk=(string)bootstrap["virtual_disk"];ulong bytes=(ulong)new FileInfo(disk).Length+DirectoryBytes(root)+(ulong)Number(policy,"external_storage_overhead_bytes",0);if(policy.ContainsKey("external_storage_roots"))foreach(object path in (IEnumerable)policy["external_storage_roots"])bytes+=DirectoryBytes(Convert.ToString(path));if(bytes>(ulong)Number(policy,"managed_total_limit_bytes",120000000000))throw new Exception("Managed storage budget exceeded");ulong available,total,free;Check(GetDiskFreeSpaceEx(Path.GetPathRoot(disk),out available,out total,out free),"Read host disk reserve");if(available<128UL*1024*1024*1024)throw new Exception("Host E: reserve below 128 GiB");Check(GetDiskFreeSpaceEx(@"C:\",out available,out total,out free),"Read system disk reserve");if(available<20UL*1024*1024*1024)throw new Exception("System C: reserve below 20 GiB");return bytes;}
    static ProcessInfo Launch(IntPtr token,string[] command,Dictionary<string,string> env,string cwd,string log)
    {SecurityAttributes sa=new SecurityAttributes { Length=Marshal.SizeOf(typeof(SecurityAttributes)),Inherit=true };IntPtr output=CreateFile(log,0x40000000,3,ref sa,2,0,IntPtr.Zero);if(output==new IntPtr(-1))throw new Win32Exception(Marshal.GetLastWin32Error(),"Create worker log");IntPtr input=CreateFile("NUL",0x80000000,3,ref sa,3,0,IntPtr.Zero);IntPtr envBlock=EnvironmentBlock(env),size=IntPtr.Zero,list=IntPtr.Zero,handles=IntPtr.Zero;try{InitializeProcThreadAttributeList(IntPtr.Zero,1,0,ref size);list=Marshal.AllocHGlobal(size);Check(InitializeProcThreadAttributeList(list,1,0,ref size),"Initialize child handle list");handles=Marshal.AllocHGlobal(IntPtr.Size*2);Marshal.WriteIntPtr(handles,0,input);Marshal.WriteIntPtr(handles,IntPtr.Size,output);Check(UpdateProcThreadAttribute(list,0,new IntPtr(0x20002),handles,new IntPtr(IntPtr.Size*2),IntPtr.Zero,IntPtr.Zero),"Restrict inherited handles");StartupInfoEx start=new StartupInfoEx();start.Info.Size=Marshal.SizeOf(typeof(StartupInfoEx));start.Info.Flags=0x100;start.Info.Input=input;start.Info.Output=output;start.Info.Error=output;start.Attributes=list;ProcessInfo child;Check(CreateProcessAsUser(token,command[0],new StringBuilder(String.Join(" ",command.Select(Quote))),IntPtr.Zero,IntPtr.Zero,true,CREATE_SUSPENDED|UNICODE_ENV|NO_WINDOW|EXTENDED|BELOW_NORMAL,envBlock,cwd,ref start,out child),"Create suspended isolated worker");return child;}finally{if(list!=IntPtr.Zero){DeleteProcThreadAttributeList(list);Marshal.FreeHGlobal(list);}if(handles!=IntPtr.Zero)Marshal.FreeHGlobal(handles);Marshal.FreeHGlobal(envBlock);CloseHandle(input);CloseHandle(output);} }
    static int ChildProbe(string[] args)
    {uint expected=UInt32.Parse(args[1]);ulong memory=UInt64.Parse(args[2]);bool inside;Check(IsProcessInJob(GetCurrentProcess(),IntPtr.Zero,out inside),"Query child membership");ExtendedLimit limit=QueryJob<ExtendedLimit>(IntPtr.Zero,9);CpuRate cpu=QueryJob<CpuRate>(IntPtr.Zero,15);bool admin=new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator);if(!inside||admin||limit.JobMemory.ToUInt64()!=memory||cpu.Rate!=expected||(cpu.Flags&5)!=5||(limit.Basic.Flags&KILL_CLOSE)==0)throw new Exception("Worker did not inherit the installed limits");if(args[0]=="descendant-probe"){Console.WriteLine("Descendant limits verified");return 0;}
        ProcessStartInfo info=new ProcessStartInfo(Process.GetCurrentProcess().MainModule.FileName,"descendant-probe "+expected+" "+memory);info.UseShellExecute=false;info.CreateNoWindow=true;info.RedirectStandardOutput=true;info.RedirectStandardError=true;using(Process child=Process.Start(info)){string text=child.StandardOutput.ReadToEnd()+child.StandardError.ReadToEnd();child.WaitForExit();if(child.ExitCode!=0)throw new Exception("Descendant verification failed: "+text);}
        StartupInfo start=new StartupInfo();start.Size=Marshal.SizeOf(typeof(StartupInfo));ProcessInfo escaped;bool escapedOk=CreateProcess(Process.GetCurrentProcess().MainModule.FileName,new StringBuilder("probe descendant-probe "+expected+" "+memory),IntPtr.Zero,IntPtr.Zero,false,CREATE_SUSPENDED|NO_WINDOW|0x01000000,IntPtr.Zero,null,ref start,out escaped);int escapeError=Marshal.GetLastWin32Error();if(escapedOk){TerminateProcess(escaped.Process,1);CloseHandle(escaped.Process);CloseHandle(escaped.Thread);throw new Exception("Job breakaway was permitted");}if(escapeError!=5)throw new Win32Exception(escapeError,"Unexpected breakaway failure");
        bool rejected=false;try{byte[] large=new byte[200*1024*1024];large[0]=1;GC.KeepAlive(large);}catch(OutOfMemoryException){rejected=true;}if(!rejected)throw new Exception("Job memory rejection failed");GC.Collect();TimeSpan before=Process.GetCurrentProcess().TotalProcessorTime;Stopwatch clock=Stopwatch.StartNew();Thread[] threads=Enumerable.Range(0,2).Select(i=>new Thread(()=>{while(clock.ElapsedMilliseconds<2500)Thread.SpinWait(10000);})).ToArray();foreach(Thread thread in threads)thread.Start();foreach(Thread thread in threads)thread.Join();double equivalent=(Process.GetCurrentProcess().TotalProcessorTime-before).TotalSeconds/clock.Elapsed.TotalSeconds;if(equivalent>0.85)throw new Exception("CPU quota was not observed");Console.WriteLine(Json.Serialize(new { passed=true,uid=WindowsIdentity.GetCurrent().User.Value,administrator=admin,cpu_rate=cpu.Rate,memory_limit_bytes=memory,memory_allocation_rejected=rejected,descendant_verified=true,breakaway_rejected=true,measured_cpu_equivalent=equivalent }));return 0;
    }
    public static int Main(string[] args)
    {try{if(args.Length>0&&(args[0]=="child-probe"||args[0]=="descendant-probe"))return ChildProbe(args);return Supervise(args);}catch(Exception error){Console.Error.WriteLine(error);try{if(WindowsIdentity.GetCurrent().User.Value=="S-1-5-18")File.WriteAllText(@"C:\ProgramData\KhorBuild\control\supervisor-last-error.txt",error.ToString());}catch{}return 1;} }
    static int Supervise(string[] args)
    {
        if(WindowsIdentity.GetCurrent().User.Value!="S-1-5-18")throw new InvalidOperationException("SYSTEM supervisor required");
        bool probe=args.Length>0&&args[0]=="probe",setup=args.Length>0&&args[0]=="setup";string root=args.Length>1?args[1]:@"C:\ProgramData\KhorBuild";
        Dictionary<string,object> bootstrap=Read(Path.Combine(root,"bootstrap.json")),policy=Read(Path.Combine(root,@"config\policy.json"));string account=(string)bootstrap["account"],sid=(string)bootstrap["account_sid"],volume=(string)bootstrap["volume"];
        MutexSecurity mutexAcl=new MutexSecurity();mutexAcl.SetAccessRuleProtection(true,false);mutexAcl.AddAccessRule(new MutexAccessRule(new SecurityIdentifier("S-1-5-18"),MutexRights.FullControl,AccessControlType.Allow));mutexAcl.AddAccessRule(new MutexAccessRule(new SecurityIdentifier("S-1-5-32-544"),MutexRights.FullControl,AccessControlType.Allow));bool created;using(Mutex slot=new Mutex(true,"Global\\KhorBuildFleetSlot",out created,mutexAcl))
        {if(!created)throw new Exception("Another supervisor owns the host slot");IntPtr job=IntPtr.Zero,token=IntPtr.Zero,restricted=IntPtr.Zero;ProfileInfo profile=new ProfileInfo();ProcessInfo child=new ProcessInfo();bool profileLoaded=false;try{
            foreach(string privilege in new[]{"SeAssignPrimaryTokenPrivilege","SeIncreaseQuotaPrivilege","SeBackupPrivilege","SeRestorePrivilege"})EnablePrivilege(privilege);
            ServiceRights(sid);byte[] plain=ProtectedData.Unprotect(File.ReadAllBytes(Path.Combine(root,@"control\account-secret.bin")),null,DataProtectionScope.LocalMachine);string password=Encoding.UTF8.GetString(plain);Check(LogonUser(account,".",password,5,0,out token),"Log on isolated build service");Array.Clear(plain,0,plain.Length);password=null;
            string expectedHome=Path.Combine(volume,"home");if((File.GetAttributes(Path.Combine(expectedHome,"NTUSER.DAT"))&FileAttributes.ReparsePoint)!=0)throw new Exception("Worker hive must not be a reparse point");
            profile.Size=Marshal.SizeOf(typeof(ProfileInfo));profile.Flags=1;profile.UserName=account;Check(LoadUserProfile(token,ref profile),"Load managed worker profile");profileLoaded=true;uint profileLength=260;StringBuilder actualProfile=new StringBuilder((int)profileLength);Check(GetUserProfileDirectory(token,actualProfile,ref profileLength),"Verify actual worker profile");if(!String.Equals(Path.GetFullPath(actualProfile.ToString()).TrimEnd('\\'),Path.GetFullPath(expectedHome).TrimEnd('\\'),StringComparison.OrdinalIgnoreCase))throw new Exception("Windows selected a temporary profile outside the managed volume");restricted=RestrictedToken(token);
            job=CreateJobObject(IntPtr.Zero,null);if(job==IntPtr.Zero)throw new Win32Exception(Marshal.GetLastWin32Error(),"Create root-owned job");uint logical=GetActiveProcessorCount(0xffff);double cpus=probe?0.5:Number(policy,"cpu_budget",6);uint rate=(uint)Math.Max(1,Math.Min(10000,Math.Floor(10000*cpus/logical)));ulong memory=probe?96UL*1024*1024:(ulong)(Number(policy,"memory_gib",16)*1024*1024*1024);
            ExtendedLimit limits=new ExtendedLimit();limits.Basic.Flags=JOB_MEMORY|KILL_CLOSE|PRIORITY|ACTIVE;limits.Basic.PriorityClass=BELOW_NORMAL;limits.Basic.ActiveProcesses=512;limits.JobMemory=new UIntPtr(memory);SetJob(job,9,limits);SetJob(job,15,new CpuRate {Flags=5,Rate=rate});
            Dictionary<string,string> env=new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);foreach(string key in new[]{"SystemRoot","WINDIR","SystemDrive","COMSPEC","PATHEXT","ProgramFiles","ProgramFiles(x86)","ProgramW6432"}){string value=Environment.GetEnvironmentVariable(key);if(value!=null)env[key]=value;}
            env["HOME"]=env["USERPROFILE"]=Path.Combine(volume,"home");env["APPDATA"]=Path.Combine(env["HOME"],@"AppData\Roaming");env["LOCALAPPDATA"]=Path.Combine(env["HOME"],@"AppData\Local");env["TEMP"]=env["TMP"]=Path.Combine(volume,"tmp");env["USERNAME"]=account;env["USERDOMAIN"]=Environment.MachineName;env["PATH"]=@"C:\Windows\System32;C:\Windows;C:\Program Files\Git\cmd";
            string envFile=Path.Combine(root,@"config\worker-env.json");if(File.Exists(envFile))foreach(var pair in Json.Deserialize<Dictionary<string,string>>(File.ReadAllText(envFile)))env[pair.Key]=pair.Value;
            if(!probe)StorageGuard(root,bootstrap,policy);
            // A SYSTEM writer must never open a log in a worker-writable
            // directory: an unprivileged reparse point could redirect it.
            string self=Process.GetCurrentProcess().MainModule.FileName;string[] command=probe?new[]{self,"child-probe",rate.ToString(),memory.ToString()}:setup?Json.Deserialize<string[]>(File.ReadAllText(Path.Combine(root,@"config\setup-command.json"))):((IEnumerable)policy["worker_command"]).Cast<object>().Select(v=>Convert.ToString(v)).ToArray();string log=Path.Combine(volume,@"admin\supervisor-logs",probe?"job-probe.log":setup?"setup-supervised.log":"runner-supervised.log");Directory.CreateDirectory(Path.GetDirectoryName(log));child=Launch(restricted,command,env,Path.Combine(volume,"home"),log);Check(AssignProcessToJobObject(job,child.Process),"Assign job before first instruction");if(ResumeThread(child.Thread)==0xffffffff)throw new Win32Exception(Marshal.GetLastWin32Error(),"Resume isolated worker");
            string policyHash;using(SHA256 hash=SHA256.Create())policyHash=String.Concat(hash.ComputeHash(File.ReadAllBytes(Path.Combine(root,@"config\policy.json"))).Select(b=>b.ToString("x2")));
            DateTime lastStorage=DateTime.MinValue;ulong managedBytes=0;string statusPath=Path.Combine(root,"status",probe?"probe-supervisor.json":"resource.json");while(WaitForSingleObject(child.Process,1000)==258){if(!probe&&(DateTime.UtcNow-lastStorage).TotalSeconds>60){managedBytes=StorageGuard(root,bootstrap,policy);lastStorage=DateTime.UtcNow;}ExtendedLimit actual=QueryJob<ExtendedLimit>(job,9);CpuRate actualCpu=QueryJob<CpuRate>(job,15);Atomic(statusPath,new {time=(DateTime.UtcNow-new DateTime(1970,1,1)).TotalSeconds,supervisor_pid=Process.GetCurrentProcess().Id,child_pid=child.Pid,policy_sha256=policyHash,cpu_budget=cpus,cpu_rate=actualCpu.Rate,logical_processors=logical,memory_limit_bytes=actual.JobMemory.ToUInt64(),peak_job_memory_bytes=actual.PeakJobMemory.ToUInt64(),managed_storage_bytes=managedBytes,storage_enforcement="sampled 60s plus fixed VHD capacity",memory_metric="aggregate private committed bytes; not an RSS cap",peak_scope="supervisor lifetime",administrator=false});}
            uint code;Check(GetExitCodeProcess(child.Process,out code),"Read worker result");if(probe)Atomic(Path.Combine(root,@"control\job-probe.json"),new {passed=code==0,exit_code=code,log=File.ReadAllText(log),time=DateTime.UtcNow.ToString("o")});return (int)code;
        }finally{if(job!=IntPtr.Zero){TerminateJobObject(job,1);CloseHandle(job);}if(child.Process!=IntPtr.Zero){TerminateProcess(child.Process,1);WaitForSingleObject(child.Process,5000);CloseHandle(child.Process);CloseHandle(child.Thread);}if(restricted!=IntPtr.Zero)CloseHandle(restricted);if(profileLoaded)UnloadUserProfile(token,profile.Profile);if(token!=IntPtr.Zero)CloseHandle(token);slot.ReleaseMutex();}}
    }
}
