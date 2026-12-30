// cpp/drivers/vfs_driver.cpp - PhysicsFS-backed VFS with stdio fallback
//
// When PhysicsFS is vendored at cpp/third_party/physfs.h, this driver uses
// PhysicsFS for transparent archive access (ZIP, 7z, PAK, etc.).
// Otherwise, it falls back to direct stdio file I/O (loose files only).
//
// Either way, the Zig side sees the same C ABI (see vfs_driver.h).

#include "vfs_driver.h"

#if __has_include(<physfs.h>)
#define ZIGINE_USE_PHYSFS 1
#include <physfs.h>
#else
#include <cstdio>
#include <cstring>
#include <sys/stat.h>
#include <dirent.h>
#include <string>
#include <vector>
#endif

#include <cstdio>

namespace {

struct ZigineVfsFileImpl {
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_File* physfs_handle = nullptr;
    bool is_write = false;
#else
    FILE* fp = nullptr;
    bool is_write = false;
#endif
};

ZigineVfsStats g_stats = {0, 0, 0};

} // namespace

extern "C" {

bool zigine_vfs_init(const char* argv0) {
#ifdef ZIGINE_USE_PHYSFS
    if (!PHYSFS_init(argv0 ? argv0 : "")) {
        std::fprintf(stderr, "PHYSFS_init failed: %s\n", PHYSFS_getLastError());
        return false;
    }
    // Allow symlink resolution for dev convenience.
    PHYSFS_permitSymbolicLinks(1);
    return true;
#else
    (void)argv0;
    return true;
#endif
}

void zigine_vfs_shutdown(void) {
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_deinit();
#endif
}

ZigineVfsStats zigine_vfs_stats(void) {
    return g_stats;
}

bool zigine_vfs_mount(const char* path, const char* mount_point, int append_to_path) {
#ifdef ZIGINE_USE_PHYSFS
    if (!PHYSFS_mount(path, mount_point, append_to_path ? 1 : 0)) {
        std::fprintf(stderr, "PHYSFS_mount('%s') failed: %s\n", path, PHYSFS_getLastError());
        return false;
    }
    return true;
#else
    // Fallback: ignore mount (we'll resolve paths directly via stdio).
    (void)mount_point;
    (void)append_to_path;
    struct stat st;
    if (stat(path, &st) != 0) {
        std::fprintf(stderr, "vfs mount stat('%s') failed\n", path);
        return false;
    }
    // We can't really "mount" in fallback mode; the path is added to a search
    // list (simplified: just verify it exists).
    return true;
#endif
}

bool zigine_vfs_unmount(const char* path) {
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_unmount(path);
    return true;
#else
    (void)path;
    return true;
#endif
}

bool zigine_vfs_exists(const char* path) {
#ifdef ZIGINE_USE_PHYSFS
    return PHYSFS_exists(path) != 0;
#else
    struct stat st;
    return stat(path, &st) == 0;
#endif
}

bool zigine_vfs_is_directory(const char* path) {
#ifdef ZIGINE_USE_PHYSFS
    return PHYSFS_isDirectory(path) != 0;
#else
    struct stat st;
    if (stat(path, &st) != 0) return false;
    return S_ISDIR(st.st_mode);
#endif
}

int64_t zigine_vfs_file_size(const char* path) {
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_Stat st;
    if (!PHYSFS_stat(path, &st)) return -1;
    return (int64_t)st.filesize;
#else
    struct stat st;
    if (stat(path, &st) != 0) return -1;
    return (int64_t)st.st_size;
#endif
}

ZigineVfsFileInfo zigine_vfs_info(const char* path) {
    ZigineVfsFileInfo info = {false, -1, false};
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_Stat st;
    if (PHYSFS_stat(path, &st)) {
        info.exists = true;
        info.size = (int64_t)st.filesize;
        info.is_directory = (st.filetype == PHYSFS_FILETYPE_DIRECTORY);
    }
#else
    struct stat st;
    if (stat(path, &st) == 0) {
        info.exists = true;
        info.size = (int64_t)st.st_size;
        info.is_directory = S_ISDIR(st.st_mode);
    }
#endif
    return info;
}

ZigineVfsFile* zigine_vfs_open_read(const char* path) {
    auto* impl = new ZigineVfsFileImpl();
    impl->is_write = false;
#ifdef ZIGINE_USE_PHYSFS
    impl->physfs_handle = PHYSFS_openRead(path);
    if (!impl->physfs_handle) {
        std::fprintf(stderr, "PHYSFS_openRead('%s') failed: %s\n", path, PHYSFS_getLastError());
        delete impl;
        return nullptr;
    }
#else
    impl->fp = std::fopen(path, "rb");
    if (!impl->fp) {
        delete impl;
        return nullptr;
    }
#endif
    g_stats.total_files_opened++;
    return (ZigineVfsFile*)impl;
}

ZigineVfsFile* zigine_vfs_open_write(const char* path) {
    auto* impl = new ZigineVfsFileImpl();
    impl->is_write = true;
#ifdef ZIGINE_USE_PHYSFS
    impl->physfs_handle = PHYSFS_openWrite(path);
    if (!impl->physfs_handle) {
        delete impl;
        return nullptr;
    }
#else
    impl->fp = std::fopen(path, "wb");
    if (!impl->fp) {
        delete impl;
        return nullptr;
    }
#endif
    return (ZigineVfsFile*)impl;
}

void zigine_vfs_close(ZigineVfsFile* f) {
    if (!f) return;
    auto* impl = (ZigineVfsFileImpl*)f;
#ifdef ZIGINE_USE_PHYSFS
    if (impl->physfs_handle) PHYSFS_close(impl->physfs_handle);
#else
    if (impl->fp) std::fclose(impl->fp);
#endif
    delete impl;
}

int64_t zigine_vfs_read(ZigineVfsFile* f, void* buf, uint64_t len) {
    if (!f) return -1;
    auto* impl = (ZigineVfsFileImpl*)f;
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_sint64 n = PHYSFS_readBytes(impl->physfs_handle, buf, len);
    if (n < 0) return -1;
    g_stats.total_bytes_read += n;
    return n;
#else
    size_t n = std::fread(buf, 1, len, impl->fp);
    g_stats.total_bytes_read += (int64_t)n;
    return (int64_t)n;
#endif
}

int64_t zigine_vfs_write(ZigineVfsFile* f, const void* buf, uint64_t len) {
    if (!f) return -1;
    auto* impl = (ZigineVfsFileImpl*)f;
#ifdef ZIGINE_USE_PHYSFS
    PHYSFS_sint64 n = PHYSFS_writeBytes(impl->physfs_handle, buf, len);
    return n < 0 ? -1 : n;
#else
    size_t n = std::fwrite(buf, 1, len, impl->fp);
    return (int64_t)n;
#endif
}

bool zigine_vfs_seek(ZigineVfsFile* f, int64_t offset) {
    if (!f) return false;
    auto* impl = (ZigineVfsFileImpl*)f;
#ifdef ZIGINE_USE_PHYSFS
    return PHYSFS_seek(impl->physfs_handle, (PHYSFS_uint64)offset) != 0;
#else
    return std::fseek(impl->fp, (long)offset, SEEK_SET) == 0;
#endif
}

int64_t zigine_vfs_tell(ZigineVfsFile* f) {
    if (!f) return -1;
    auto* impl = (ZigineVfsFileImpl*)f;
#ifdef ZIGINE_USE_PHYSFS
    return (int64_t)PHYSFS_tell(impl->physfs_handle);
#else
    return (int64_t)std::ftell(impl->fp);
#endif
}

bool zigine_vfs_eof(ZigineVfsFile* f) {
    if (!f) return true;
    auto* impl = (ZigineVfsFileImpl*)f;
#ifdef ZIGINE_USE_PHYSFS
    return PHYSFS_eof(impl->physfs_handle) != 0;
#else
    return std::feof(impl->fp) != 0;
#endif
}

int64_t zigine_vfs_enumerate(const char* dir, ZigineVfsEnumerateCallback cb, void* user_data) {
    if (!cb) return 0;
#ifdef ZIGINE_USE_PHYSFS
    char** list = PHYSFS_enumerateFiles(dir);
    if (!list) return 0;
    int64_t count = 0;
    for (char** p = list; *p; ++p) {
        cb(*p, user_data);
        count++;
    }
    PHYSFS_freeList(list);
    return count;
#else
    DIR* d = opendir(dir);
    if (!d) return 0;
    int64_t count = 0;
    struct dirent* ent;
    while ((ent = readdir(d)) != nullptr) {
        if (ent->d_name[0] == '.' && (ent->d_name[1] == 0 ||
            (ent->d_name[1] == '.' && ent->d_name[2] == 0))) {
            continue;
        }
        cb(ent->d_name, user_data);
        count++;
    }
    closedir(d);
    return count;
#endif
}

} // extern "C"
