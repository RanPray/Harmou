/* Stands before lavapipe in tests on a computer: HarmonyOS passes files for "drawn" between programs, and lavapipe has none.
 * Here everything is waited for instead, so each such file is -1, which Vulkan takes for done long ago. */
#define VK_NO_PROTOTYPES
#include <dlfcn.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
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

/* What lavapipe has to say goes to HarmonyOS' log. */
static VkBool32 told(VkDebugUtilsMessageSeverityFlagBitsEXT how, VkDebugUtilsMessageTypeFlagsEXT kind, const VkDebugUtilsMessengerCallbackDataEXT *d, void *u) {
    static unsigned n; char line[600]; strncpy(line, d->pMessage ? d->pMessage : "", 599); line[599] = 0;
    for (char *c = line; *c; c++) if (*c == '\n') *c = '|';
    if (n++ < 400) HiLogPrint(3, 6, 0xD001400, "mshvk", "lavapipe: %{public}s", line);
    return 0;
}
static VkResult create_instance(const VkInstanceCreateInfo *c, const VkAllocationCallbacks *a, VkInstance *i) {
    const char *names[64]; uint32_t n = 0; int there = 0;
    for (; n < c->enabledExtensionCount && n < 63; n++) { names[n] = c->ppEnabledExtensionNames[n]; there |= !strcmp(names[n], "VK_EXT_debug_utils"); }
    if (!there) names[n++] = "VK_EXT_debug_utils";
    VkInstanceCreateInfo k = *c; k.enabledExtensionCount = n; k.ppEnabledExtensionNames = names;
    VkResult r = ((PFN_vkCreateInstance)theirs(0, "vkCreateInstance"))(&k, a, i);
    if (r) return ((PFN_vkCreateInstance)theirs(0, "vkCreateInstance"))(c, a, i);
    VkDebugUtilsMessengerCreateInfoEXT m = {VK_STRUCTURE_TYPE_DEBUG_UTILS_MESSENGER_CREATE_INFO_EXT, .messageSeverity = 0x1100, .messageType = 7, .pfnUserCallback = told};
    VkDebugUtilsMessengerEXT out;
    PFN_vkCreateDebugUtilsMessengerEXT f = (void *)theirs(*i, "vkCreateDebugUtilsMessengerEXT");
    if (f) f(*i, &m, 0, &out);
    return 0;
}
static VkResult create_layout(VkDevice d, const VkDescriptorSetLayoutCreateInfo *c, const VkAllocationCallbacks *a, VkDescriptorSetLayout *l) {
    VkResult r = OF(d, vkCreateDescriptorSetLayout)(d, c, a, l);
    if (r) HiLogPrint(3, 6, 0xD001400, "mshvk", "layout refused: %{public}d", r);
    return r;
}
static VkResult allocate_sets(VkDevice d, const VkDescriptorSetAllocateInfo *i, VkDescriptorSet *s) {
    for (uint32_t k = 0; k < i->descriptorSetCount; k++) if (!i->pSetLayouts[k]) {
        static unsigned n; if (n++ < 20) HiLogPrint(3, 6, 0xD001400, "mshvk", "a set without a layout: %{public}d of %{public}d", (int)k, (int)i->descriptorSetCount);
        return VK_ERROR_OUT_OF_POOL_MEMORY;
    }
    return OF(d, vkAllocateDescriptorSets)(d, i, s);
}

/* HarmonyOS reads what it draws on, also where it did not say so when it made the picture; lavapipe faults then. */
enum { DRAWN = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, READ = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT, DEPTH = VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT };
static VkImageUsageFlags also(VkImageUsageFlags u) { return u & DEPTH ? u : u & DRAWN ? u | READ | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT : u | READ; }
static VkResult create_image(VkDevice d, const VkImageCreateInfo *c, const VkAllocationCallbacks *a, VkImage *i) {
    VkImageCreateInfo k = *c; k.usage = also(k.usage);
    return OF(d, vkCreateImage)(d, &k, a, i);
}
static VkResult create_view(VkDevice d, const VkImageViewCreateInfo *c, const VkAllocationCallbacks *a, VkImageView *v) {
    for (VkBaseOutStructure *p = (void *)c->pNext; p; p = p->pNext) if (p->sType == VK_STRUCTURE_TYPE_IMAGE_VIEW_USAGE_CREATE_INFO) ((VkImageViewUsageCreateInfo *)p)->usage = also(((VkImageViewUsageCreateInfo *)p)->usage);
    return OF(d, vkCreateImageView)(d, c, a, v);
}
/* What was written last, for the case that lavapipe faults on it. */
static void update_sets(VkDevice d, uint32_t n, const VkWriteDescriptorSet *w, uint32_t m, const VkCopyDescriptorSet *c) {
    static unsigned seen;
    for (uint32_t i = 0; i < n; i++) if (w[i].descriptorType < 32 && !(__atomic_load_n(&seen, __ATOMIC_RELAXED) >> w[i].descriptorType & 1)) {
        seen |= 1u << w[i].descriptorType;
        HiLogPrint(3, 6, 0xD001400, "mshvk", "first write of type %{public}d, %{public}d of them", w[i].descriptorType, w[i].descriptorCount);
    }
    OF(d, vkUpdateDescriptorSets)(d, n, w, m, c);
}

/* Shaders that lavapipe refuses are kept in /data/refused-*.spv. */
static struct { VkShaderModule m; void *code; size_t size; } modules[4096];
static unsigned last_module;
static VkResult create_module(VkDevice d, const VkShaderModuleCreateInfo *c, const VkAllocationCallbacks *a, VkShaderModule *m) {
    /* HarmonyOS' shaders write "ArrayStride 0" where the distance means nothing; Mesa wants none then. drivers/mesa has a patch for it. */
    VkShaderModuleCreateInfo without = *c; const uint32_t *in = c->pCode; uint32_t words = c->codeSize / 4, n = 5, *code = malloc(c->codeSize);
    if (code && words > 5) {
        memcpy(code, in, 20);
        for (uint32_t i = 5; i < words && in[i] >> 16; i += in[i] >> 16) { uint32_t len = in[i] >> 16; if (i + len > words) break; if (in[i] == (4 << 16 | 71) && in[i + 2] == 6 && !in[i + 3]) continue; memcpy(code + n, in + i, len * 4); n += len; }
        without.pCode = code; without.codeSize = n * 4; c = &without;
    }
    VkResult r = OF(d, vkCreateShaderModule)(d, c, a, m);
    if (!r) {
        unsigned i = __atomic_fetch_add(&last_module, 1, __ATOMIC_RELAXED) % 4096;
        void *k = malloc(c->codeSize); if (k) { memcpy(k, c->pCode, c->codeSize); free(modules[i].code); modules[i].m = *m; modules[i].size = c->codeSize; modules[i].code = k; }
    }
    free(code);
    return r;
}
static VkResult create_pipelines(VkDevice d, VkPipelineCache cache, uint32_t n, const VkGraphicsPipelineCreateInfo *c, const VkAllocationCallbacks *a, VkPipeline *out) {
    VkResult r = OF(d, vkCreateGraphicsPipelines)(d, cache, n, c, a, out);
    static unsigned count;
    if (r < 0) for (uint32_t s = 0; s < c->stageCount && count < 16; s++) {
        const void *code = 0; size_t size = 0;
        for (const VkBaseInStructure *p = c->pStages[s].pNext; p; p = p->pNext) if (p->sType == VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO) { code = ((VkShaderModuleCreateInfo *)p)->pCode; size = ((VkShaderModuleCreateInfo *)p)->codeSize; }
        for (unsigned i = 0; i < 4096 && !code; i++) if (modules[i].m && modules[i].m == c->pStages[s].module) { code = modules[i].code; size = modules[i].size; }
        HiLogPrint(3, 6, 0xD001400, "mshvk", "pipeline refused: %{public}d, stage %{public}x, flags %{public}x, %{public}d bytes, chain %{public}d", r, c->pStages[s].stage, c->flags, (int)size, c->pNext ? (int)((VkBaseInStructure *)c->pNext)->sType : 0);
        char name[40]; snprintf(name, sizeof name, "/data/refused-%02u.spv", count++);
        int f = code ? open(name, O_CREAT | O_WRONLY | O_TRUNC, 0644) : -1; if (f >= 0) { write(f, code, size); close(f); }
    }
    return r;
}

static void *own(const char *name) {
    static const struct { const char *name; void *f; } all[] = {
        {"vkGetInstanceProcAddr", vk_icdGetInstanceProcAddr}, {"vkGetDeviceProcAddr", device_function},
        {"vkEnumerateDeviceExtensionProperties", extensions}, {"vkCreateDevice", create_device},
        {"vkGetDeviceQueue", get_queue}, {"vkGetDeviceQueue2", get_queue2}, {"vkCreateSemaphore", create_semaphore}, {"vkCreateFence", create_fence},
        {"vkCreateInstance", create_instance}, {"vkCreateImage", create_image}, {"vkCreateImageView", create_view}, {"vkUpdateDescriptorSets", update_sets}, {"vkCreateDescriptorSetLayout", create_layout}, {"vkAllocateDescriptorSets", allocate_sets},
        {"vkCreateShaderModule", create_module}, {"vkCreateGraphicsPipelines", create_pipelines},
        {"vkImportSemaphoreFdKHR", import_semaphore}, {"vkGetSemaphoreFdKHR", semaphore_file},
        {"vkImportFenceFdKHR", import_fence}, {"vkGetFenceFdKHR", fence_file},
        {"vkGetPhysicalDeviceExternalSemaphoreProperties", semaphore_properties}, {"vkGetPhysicalDeviceExternalSemaphorePropertiesKHR", semaphore_properties},
        {"vkGetPhysicalDeviceExternalFenceProperties", fence_properties}, {"vkGetPhysicalDeviceExternalFencePropertiesKHR", fence_properties},
    };
    for (unsigned i = 0; i < sizeof all / sizeof *all; i++) if (!strcmp(name, all[i].name)) return all[i].f;
    return 0;
}
