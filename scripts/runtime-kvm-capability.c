#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/kvm.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

static void require(int ok, const char *operation) {
    if (!ok) {
        fprintf(stderr, "%s: %s\n", operation, strerror(errno));
        exit(1);
    }
}

int main(void) {
    alarm(5);
    int kvm = open("/dev/kvm", O_RDWR | O_CLOEXEC);
    require(kvm >= 0, "open /dev/kvm");
    int api = ioctl(kvm, KVM_GET_API_VERSION, 0);
    require(api == KVM_API_VERSION, "KVM API version");
    int vm = ioctl(kvm, KVM_CREATE_VM, 0);
    require(vm >= 0, "create private VM");
    size_t bytes = 2u * 1024u * 1024u;
    uint8_t *memory = mmap(NULL, bytes, PROT_READ | PROT_WRITE,
                          MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    require(memory != MAP_FAILED, "allocate private guest memory");
    struct kvm_userspace_memory_region region = {
        .slot = 0, .flags = 0, .guest_phys_addr = 0,
        .memory_size = bytes, .userspace_addr = (uintptr_t)memory
    };
    require(ioctl(vm, KVM_SET_USER_MEMORY_REGION, &region) == 0, "map private guest memory");
    int cpu = ioctl(vm, KVM_CREATE_VCPU, 0);
    require(cpu >= 0, "create private vCPU");
    int run_bytes = ioctl(kvm, KVM_GET_VCPU_MMAP_SIZE, 0);
    require(run_bytes >= (int)sizeof(struct kvm_run), "vCPU mapping size");
    struct kvm_run *run = mmap(NULL, (size_t)run_bytes, PROT_READ | PROT_WRITE,
                               MAP_SHARED, cpu, 0);
    require(run != MAP_FAILED, "map private vCPU");
    struct kvm_sregs segments;
    require(ioctl(cpu, KVM_GET_SREGS, &segments) == 0, "get private segment registers");
    segments.cs.base = 0;
    segments.cs.selector = 0;
    require(ioctl(cpu, KVM_SET_SREGS, &segments) == 0, "set real-mode code segment");
    const uint8_t program[] = {0xb0, 0x4b, 0xe6, 0xe9, 0xf4};
    memcpy(memory + 0x1000, program, sizeof(program));
    struct kvm_regs registers = {.rip = 0x1000, .rsp = 0x2000, .rflags = 2};
    require(ioctl(cpu, KVM_SET_REGS, &registers) == 0, "set private guest registers");
    int wrote = 0, halted = 0;
    for (int step = 0; step < 8; step++) {
        require(ioctl(cpu, KVM_RUN, 0) == 0, "run private guest");
        if (run->exit_reason == KVM_EXIT_IO) {
            require(run->io.direction == KVM_EXIT_IO_OUT && run->io.port == 0xe9 &&
                    run->io.size == 1 && run->io.count == 1 &&
                    run->io.data_offset < (uint64_t)run_bytes, "expected guest output exit");
            require(*((uint8_t *)run + run->io.data_offset) == 0x4b, "expected guest byte");
            wrote++;
        } else if (run->exit_reason == KVM_EXIT_HLT) {
            halted = 1;
            break;
        } else {
            fprintf(stderr, "unexpected private guest exit: %u\n", run->exit_reason);
            return 1;
        }
    }
    require(wrote == 1 && halted, "guest output and halt completed");
    munmap(run, (size_t)run_bytes);
    close(cpu);
    close(vm);
    munmap(memory, bytes);
    close(kvm);
    printf("{\"kvmApiVersion\":%d,\"guestBytes\":%zu,\"outputByte\":75,"
           "\"guestOutputObserved\":true,\"guestHaltObserved\":true,"
           "\"privateVmAndVcpuClosed\":true,\"pid\":%ld,\"uid\":%ld,"
           "\"effectiveUid\":%ld,\"gid\":%ld}\n", api, bytes,
           (long)getpid(), (long)getuid(), (long)geteuid(), (long)getgid());
    return 0;
}
