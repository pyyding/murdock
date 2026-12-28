// simctl openurl and launch need a part of Xcode this phone lacks; with no SDK, every call goes through the Objective-C runtime.
typedef void *id; typedef void *SEL; typedef unsigned long size_t;
extern int printf(const char*,...); extern void *dlopen(const char*,int); extern void *dlsym(void*,const char*);
extern int open(const char*,int,...); extern long read(int,void*,size_t); extern int close(int); extern int unlink(const char*);
extern int usleep(unsigned); extern int fflush(void*);
// Device > Rotate sends a GSEvent of type 50 to PurpleWorkspacePort; `to` is a UIDeviceOrientation (1 upright, 3 island left).
static int turn(int to){
  unsigned *self=dlsym((void*)-2,"mach_task_self_"),*boot=dlsym((void*)-2,"bootstrap_port"),port=0;
  int (*find)(unsigned,const char*,unsigned*)=dlsym((void*)-2,"bootstrap_look_up");
  int (*send)(void*,int,unsigned,unsigned,unsigned,unsigned,unsigned)=dlsym((void*)-2,"mach_msg");
  if(!self||!boot||!find||!send) return -1;
  int r=find(*boot,"PurpleWorkspacePort",&port); if(r) return r;
  unsigned m[28]; for(int i=0;i<28;i++) m[i]=0;
  m[0]=0x13; m[1]=112; m[2]=port; m[5]=123; m[6]=50|0x20000; m[0x48/4]=4; m[0x4c/4]=to;
  return send(m,1|0x10,112,0,0,2000,0);
}
int main(int c,char**v){ if(c<2) return 1;
  void*o=dlopen("/usr/lib/libobjc.A.dylib",2);
  dlopen("/System/Library/Frameworks/Foundation.framework/Foundation",2);
  dlopen("/System/Library/Frameworks/CoreServices.framework/CoreServices",2);
  id (*cls)(const char*)=dlsym(o,"objc_getClass"); SEL (*sel)(const char*)=dlsym(o,"sel_registerName"); void*ms=dlsym(o,"objc_msgSend");
  #define M(r,...) ((r(*)(id,SEL,##__VA_ARGS__))ms)
  id str=cls("NSString"); id W=M(id)(cls("LSApplicationWorkspace"),sel("defaultWorkspace"));
  const char*f=v[1]; printf("bridge ready %s ws=%p\n",f,W); fflush(0);
  for(int left=1800;left;left--){ char b[4096]; int fd=open(f,0); if(fd>=0){ long n=read(fd,b,4095); close(fd); unlink(f); if(n>0){ b[n]=0; if(n>5&&b[0]=='t'&&b[1]=='u'&&b[2]=='r'&&b[3]=='n'&&b[4]==' '){ printf("turn %c -> %x\n",b[5],turn(b[5]-'0')); fflush(0); continue; } while(n&&b[n-1]<=32)b[--n]=0;
      id s=M(id,const char*)(str,sel("stringWithUTF8String:"),b); id err=0;
      id u=M(id,id)(cls("NSURL"),sel("URLWithString:"),s); signed char ok=M(signed char,id,id,id*)(W,sel("openURL:withOptions:error:"),u,0,&err);
      const char*e= err? M(const char*)(M(id)(err,sel("description")),sel("UTF8String")):""; printf("%s -> %d %s\n",b,ok,e); fflush(0);} }
    usleep(50000);}
  return 0; }
