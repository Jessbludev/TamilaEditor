// cpp/drivers/vfs_driver.h - Virtual File System driver C ABI for Zig
//
// Wraps PhysicsFS to provide transparent access to assets inside ZIP/7z/etc.
// When PhysicsFS is not available, falls back to direct stdio file I/O so
// the engine still runs in dev mode (loose files).
//
// Usage:
//   zigine_vfs_init(nullptr);
//   zigine_vfs_mount("assets/", "/", 0);           // mount dir at root
//   zigine_vfs_mount("assets.pak", "/", 1);        // mount archive (append)
//   if (zigine_vfs_exists("/textures/wall.png")) {
//       ZigineVfsFile* f = zigine_vfs_open_read("/textures/wall.png");
//       uint8_t buf[1024];
//       int64_t n = zigine_vfs_read(f, buf, sizeof(buf));
//       zigine_vfs_close(f);
//   }
//   zigine_vfs_shutdown();

#pragma once
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ZigineVfsFile ZigineVfsFile;

typedef struct {
    int64_t total_bytes_read;
    int64_t total_files_opened;
    int64_t total_bytes_allocated;
} ZigineVfsStats;

typedef struct {
    bool exists;
    int64_t size;
    bool is_directory;
} ZigineVfsFileInfo;

bool zigine_vfs_init(const char* argv0);
void zigine_vfs_shutdown(void);
ZigineVfsStats zigine_vfs_stats(void);

/// Mount a directory or archive at `mount_point` (e.g. "/" for root).
/// `append_to_path`: 0 = prepend (higher priority), 1 = append (lower priority).
bool zigine_vfs_mount(const char* path, const char* mount_point, int append_to_path);
bool zigine_vfs_unmount(const char* path);

bool zigine_vfs_exists(const char* path);
bool zigine_vfs_is_directory(const char* path);
int64_t zigine_vfs_file_size(const char* path);
ZigineVfsFileInfo zigine_vfs_info(const char* path);

ZigineVfsFile* zigine_vfs_open_read(const char* path);
ZigineVfsFile* zigine_vfs_open_write(const char* path);
void zigine_vfs_close(ZigineVfsFile* f);

/// Returns bytes read, or -1 on error.
int64_t zigine_vfs_read(ZigineVfsFile* f, void* buf, uint64_t len);
/// Returns bytes written, or -1 on error.
int64_t zigine_vfs_write(ZigineVfsFile* f, const void* buf, uint64_t len);
bool zigine_vfs_seek(ZigineVfsFile* f, int64_t offset);
int64_t zigine_vfs_tell(ZigineVfsFile* f);
bool zigine_vfs_eof(ZigineVfsFile* f);

/// Enumerate files in a directory. Callback per entry.
/// Returns total count.
typedef void (*ZigineVfsEnumerateCallback)(const char* path, void* user_data);
int64_t zigine_vfs_enumerate(const char* dir, ZigineVfsEnumerateCallback cb, void* user_data);

#ifdef __cplusplus
}
#endif
