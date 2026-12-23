// 测量用：记下每一帧真正上屏的时刻。编成动态库，启动时用 DYLD_INSERT_LIBRARIES 挂进自己的测量程序。
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>

static id<CAMetalDrawable> (*original)(CAMetalLayer *, SEL);
static FILE *out;

static id<CAMetalDrawable> next(CAMetalLayer *self, SEL cmd) {
  id<CAMetalDrawable> drawable = original(self, cmd);
  [drawable addPresentedHandler:^(id<MTLDrawable> d) {
    fprintf(out, "%.6f\n", d.presentedTime);
  }];
  return drawable;
}

__attribute__((constructor)) static void start(void) {
  // 不让系统把后台进程的定时器放慢，前台程序本来也不会被放慢
  static id<NSObject> awake;
  awake = [NSProcessInfo.processInfo beginActivityWithOptions:NSActivityUserInitiated | NSActivityLatencyCritical reason:@"测量"];
  const char *path = getenv("PRESENT_LOG");
  if (!path || !(out = fopen(path, "w"))) return;
  Method m = class_getInstanceMethod(CAMetalLayer.class, @selector(nextDrawable));
  original = (void *)method_setImplementation(m, (IMP)next);
}

__attribute__((destructor)) static void stop(void) {
  if (out) fflush(out);
}
