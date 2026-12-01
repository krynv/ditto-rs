// What harness.cpp and harness_net.cpp share. Only standard types cross this line, because
// harness_net.cpp is compiled with `long` as a 32-bit type (see shim/app_shim.h).
#pragma once
#include <stddef.h>
#include <string>
#include <vector>

typedef std::vector<unsigned char> Bytes;

bool read_file(const char *path, Bytes &out);
std::string to_hex(const unsigned char *data, size_t len);
std::string hex_of(const char *text);
/// SHA-256 with Ditto's own sha2.cpp, as hexadecimal digits.
std::string sha256_hex(const unsigned char *data, size_t len);
/// Give CEncryption this many random bytes to draw from (random_shim.cpp).
void shim_set_random(const unsigned char *bytes, size_t len);
size_t shim_random_used();

/// A clip as a receiver holds it.
struct Format { std::string name; Bytes data; };
struct Clip { std::string desc, computer, ip; int manual, respondPort; std::vector<Format> formats; };
/// Print what a receiver kept: a line per clip, a line per format, then "kept <clips>".
void print_kept(const std::vector<Clip> &list);

/// The commands that use sockets (harness_net.cpp): net-send and net-recv.
int net_main(int argc, char **argv);
/// The commands that copy files (harness_files.cpp): files-request and the like.
int files_main(int argc, char **argv);
