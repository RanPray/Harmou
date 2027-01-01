/* Stands before lavapipe in tests on a computer: HarmonyOS passes files for "drawn" between programs, and lavapipe has none.
 * Here everything is waited for instead, so each such file is -1, which Vulkan takes for done long ago. */
#define VK_NO_PROTOTYPES
#include <dlfcn.h>
#include <poll.h>
#include <string.h>
#include <unistd.h>
#include <vulkan/vulkan.h>

#define API __attribute__((visibility("default")))
static PFN_vkGetInstanceProcAddr theirs;
static PFN_vkVoidFunction (*theirs_physical)(VkInstance, const char *);
static PFN_vkGetDeviceProcAddr of_device;
static VkInstance instance;
/* One device and one queue is all that lavapipe has in a program. */
static VkQueue queue;
static const char *const MORE[] = {"VK_KHR_external_semaphore_fd", "VK_KHR_external_fence_fd"};
#define OF(d, n) ((PFN_##n)of_device(d, #n))

static void *own(const char *name);
static void load(void) {
    if (theirs) return;
    void *l = dlopen("/vendor/lib64/passthrough/vulkan.lvp.so", RTLD_NOW | RTLD_LOCAL);
    if (!l) return;
    theirs_physical = (PFN_vkVoidFunction(*)(VkInstance, const char *))dlsym(l, "vk_icdGetPhysicalDeviceProcAddr");
    theirs = (PFN_vkGetInstanceProcAddr)dlsym(l, "vk_icdGetInstanceProcAddr");
}
API PFN_vkVoidFunction vk_icdGetInstanceProcAddr(VkInstance i, const char *name) {
    load();
    if (!theirs) return 0;
    if (i) instance = i;
    void *f = own(name);
    return f ? (PFN_vkVoidFunction)f : theirs(i, name);
}
API PFN_vkVoidFunction vk_icdGetPhysicalDeviceProcAddr(VkInstance i, const char *name) {
    load();
    PFN_vkVoidFunction f = theirs_physical ? theirs_physical(i, name) : 0;
    void *mine = f ? own(name) : 0;
    return mine ? (PFN_vkVoidFunction)mine : f;
}
API VkResult vk_icdNegotiateLoaderICDInterfaceVersion(uint32_t *v) { if (*v > 5) *v = 5; return VK_SUCCESS; }

static VkResult extensions(VkPhysicalDevice p, const char *layer, uint32_t *n, VkExtensionProperties *out) {
    PFN_vkEnumerateDeviceExtensionProperties f = (void *)theirs(instance, "vkEnumerateDeviceExtensionProperties");
    uint32_t room = *n, have = 0;
    VkResult r = f(p, layer, &have, 0);
    if (r || layer) { return layer ? f(p, layer, n, out) : r; }
    *n = have + 2;
    if (!out) return VK_SUCCESS;
    if (room < have + 2) { *n = room; return f(p, layer, n, out); }
    r = f(p, layer, &have, out);
    for (int i = 0; i < 2; i++) { memset(out + have + i, 0, sizeof *out); strcpy(out[have + i].extensionName, MORE[i]); out[have + i].specVersion = 1; }
    return r;
}
extern int HiLogPrint(int type, int level, unsigned domain, const char *tag, const char *format, ...);
static VkResult create_device(VkPhysicalDevice p, const VkDeviceCreateInfo *c, const VkAllocationCallbacks *a, VkDevice *d) {
    const char *names[256];
    VkDeviceCreateInfo k = *c;
    uint32_t n = 0;
    for (uint32_t i = 0; i < c->enabledExtensionCount && n < 256; i++) {
        const char *e = c->ppEnabledExtensionNames[i];
        int there = 0;
        static VkExtensionProperties all[300];
        uint32_t m = 300;
        ((PFN_vkEnumerateDeviceExtensionProperties)theirs(instance, "vkEnumerateDeviceExtensionProperties"))(p, 0, &m, all);
        for (uint32_t j = 0; j < m; j++) there |= !strcmp(e, all[j].extensionName);
        if (there) names[n++] = e; else HiLogPrint(3, 6, 0xD001400, "mshvk", "lavapipe has no %{public}s", e);
    }
    k.enabledExtensionCount = n; k.ppEnabledExtensionNames = names;
    VkResult r = ((PFN_vkCreateDevice)theirs(instance, "vkCreateDevice"))(p, &k, a, d);
    if (r) return r;
    of_device = (PFN_vkGetDeviceProcAddr)theirs(instance, "vkGetDeviceProcAddr");
    return r;
}
static void get_queue(VkDevice d, uint32_t family, uint32_t i, VkQueue *q) { OF(d, vkGetDeviceQueue)(d, family, i, q); if (*q) queue = *q; }
static void get_queue2(VkDevice d, const VkDeviceQueueInfo2 *i, VkQueue *q) { OF(d, vkGetDeviceQueue2)(d, i, q); if (*q) queue = *q; }
static PFN_vkVoidFunction device_function(VkDevice d, const char *name) { void *f = own(name); return f ? (PFN_vkVoidFunction)f : of_device(d, name); }

/* A chain without the wish to hand the thing on as a file. */
#define WITHOUT(kind, name, make) \
    static VkResult name(VkDevice d, const kind *c, const VkAllocationCallbacks *a, void *out) { \
        kind k = *c; VkBaseOutStructure *at = (VkBaseOutStructure *)&k; \
        while (at->pNext && at->pNext->sType != VK_STRUCTURE_TYPE_EXPORT_SEMAPHORE_CREATE_INFO && at->pNext->sType != VK_STRUCTURE_TYPE_EXPORT_FENCE_CREATE_INFO) at = at->pNext; \
        VkBaseOutStructure *was = at->pNext; if (was) at->pNext = was->pNext; \
        VkResult r = OF(d, make)(d, &k, a, out); if (was) at->pNext = was; return r; }
WITHOUT(VkSemaphoreCreateInfo, create_semaphore, vkCreateSemaphore)
WITHOUT(VkFenceCreateInfo, create_fence, vkCreateFence)

static void wait_for(int fd) { struct pollfd p = {fd, POLLIN, 0}; if (fd >= 0) { poll(&p, 1, 3000); close(fd); } }
static VkResult import_semaphore(VkDevice d, const VkImportSemaphoreFdInfoKHR *i) {
    wait_for(i->fd);
    VkSubmitInfo s = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .signalSemaphoreCount = 1, .pSignalSemaphores = &i->semaphore};
    return OF(d, vkQueueSubmit)(queue, 1, &s, 0);
}
static VkResult semaphore_file(VkDevice d, const VkSemaphoreGetFdInfoKHR *i, int *fd) {
    VkPipelineStageFlags all = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
    VkSubmitInfo s = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .waitSemaphoreCount = 1, .pWaitSemaphores = &i->semaphore, .pWaitDstStageMask = &all};
    *fd = -1;
    VkResult r = OF(d, vkQueueSubmit)(queue, 1, &s, 0);
    return r ? r : OF(d, vkQueueWaitIdle)(queue);
}
static VkResult import_fence(VkDevice d, const VkImportFenceFdInfoKHR *i) {
    wait_for(i->fd);
    OF(d, vkResetFences)(d, 1, &i->fence);
    return OF(d, vkQueueSubmit)(queue, 0, 0, i->fence);
}
static VkResult fence_file(VkDevice d, const VkFenceGetFdInfoKHR *i, int *fd) {
    *fd = -1;
    VkResult r = OF(d, vkWaitForFences)(d, 1, &i->fence, 1, ~0ull);
    return r ? r : OF(d, vkResetFences)(d, 1, &i->fence);
}
static void semaphore_properties(VkPhysicalDevice p, const VkPhysicalDeviceExternalSemaphoreInfo *i, VkExternalSemaphoreProperties *o) {
    int yes = i->handleType == VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT;
    o->exportFromImportedHandleTypes = o->compatibleHandleTypes = yes ? i->handleType : 0; o->externalSemaphoreFeatures = yes ? 3 : 0;
}
static void fence_properties(VkPhysicalDevice p, const VkPhysicalDeviceExternalFenceInfo *i, VkExternalFenceProperties *o) {
    int yes = i->handleType == VK_EXTERNAL_FENCE_HANDLE_TYPE_SYNC_FD_BIT;
    o->exportFromImportedHandleTypes = o->compatibleHandleTypes = yes ? i->handleType : 0; o->externalFenceFeatures = yes ? 3 : 0;
}

static void *own(const char *name) {
    static const struct { const char *name; void *f; } all[] = {
        {"vkGetInstanceProcAddr", vk_icdGetInstanceProcAddr}, {"vkGetDeviceProcAddr", device_function},
        {"vkEnumerateDeviceExtensionProperties", extensions}, {"vkCreateDevice", create_device},
        {"vkGetDeviceQueue", get_queue}, {"vkGetDeviceQueue2", get_queue2}, {"vkCreateSemaphore", create_semaphore}, {"vkCreateFence", create_fence},
        {"vkImportSemaphoreFdKHR", import_semaphore}, {"vkGetSemaphoreFdKHR", semaphore_file},
        {"vkImportFenceFdKHR", import_fence}, {"vkGetFenceFdKHR", fence_file},
        {"vkGetPhysicalDeviceExternalSemaphoreProperties", semaphore_properties}, {"vkGetPhysicalDeviceExternalSemaphorePropertiesKHR", semaphore_properties},
        {"vkGetPhysicalDeviceExternalFenceProperties", fence_properties}, {"vkGetPhysicalDeviceExternalFencePropertiesKHR", fence_properties},
    };
    for (unsigned i = 0; i < sizeof all / sizeof *all; i++) if (!strcmp(name, all[i].name)) return all[i].f;
    return 0;
}
