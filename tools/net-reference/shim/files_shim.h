// Stand-in for what Ditto's FileSend.cpp, FileRecieve.cpp and Md5.cpp take from Windows, MFC and
// the rest of the application, on top of app_shim.h: files, file times, folders, a CF_HDROP and
// the classes a clip is made of. Strings are UTF-8 throughout, paths are those of this system.
#pragma once
#include <map>
#include <stdlib.h>
#include <string>
#include <sys/stat.h>
#include <sys/types.h>
#include <utime.h>
#include <vector>

typedef unsigned long long ULONGLONG;

#include <app_shim.h> // last, because `long` is 32 bits after it

typedef unsigned int UINT;
typedef unsigned int ULONG;
typedef void *HGLOBAL;
typedef void *HDROP;
typedef BYTE *LPBYTE;
typedef const TCHAR *LPCTSTR;
#define ZeroMemory(at, size) memset(at, 0, size)
#define MAX_PATH 260
#define CF_HDROP 15

// ---- memory that Windows hands around by a handle ----------------------------------------------

// The size of each block, which GlobalSize knows on Windows.
inline std::map<void *, size_t> &global_sizes() { static std::map<void *, size_t> sizes; return sizes; }
inline HGLOBAL NewGlobalP(const void *data, size_t size)
{
	void *block = malloc(size ? size : 1);
	memcpy(block, data, size);
	global_sizes()[block] = size;
	return block;
}
inline void *GlobalLock(HGLOBAL block) { return block; }
inline BOOL GlobalUnlock(HGLOBAL) { return TRUE; }

// ---- CF_HDROP ----------------------------------------------------------------------------------------

struct DROPFILES
{
	DWORD pFiles;
	int x, y;
	BOOL fNC;
	BOOL fWide;
};

// The paths of a DROPFILES with UTF-16 paths, as UTF-8.
inline std::vector<std::string> drop_paths(HDROP drop)
{
	std::vector<std::string> paths;
	size_t size = global_sizes()[drop];
	if(size < sizeof(DROPFILES)) return paths;
	const DROPFILES *head = (const DROPFILES *)drop;
	const unsigned char *data = (const unsigned char *)drop;
	std::string path;
	for(size_t at = head->pFiles; head->fWide && at + 1 < size; at += 2)
	{
		unsigned int c = data[at] | data[at + 1] << 8;
		if(c == 0)
		{
			if(path.empty()) break;
			paths.push_back(path);
			path.clear();
			continue;
		}
		if(c >= 0xd800 && c < 0xdc00 && at + 3 < size)
		{
			c = 0x10000 + ((c - 0xd800) << 10) + ((data[at + 2] | data[at + 3] << 8) - 0xdc00);
			at += 2;
		}
		if(c < 0x80) path += (char)c;
		else if(c < 0x800) { path += (char)(0xc0 | c >> 6); path += (char)(0x80 | (c & 0x3f)); }
		else if(c < 0x10000) { path += (char)(0xe0 | c >> 12); path += (char)(0x80 | (c >> 6 & 0x3f)); path += (char)(0x80 | (c & 0x3f)); }
		else { path += (char)(0xf0 | c >> 18); path += (char)(0x80 | (c >> 12 & 0x3f)); path += (char)(0x80 | (c >> 6 & 0x3f)); path += (char)(0x80 | (c & 0x3f)); }
	}
	return paths;
}

inline UINT DragQueryFile(HDROP drop, int index, TCHAR *out, UINT size)
{
	std::vector<std::string> paths = drop_paths(drop);
	if(index < 0) return (UINT)paths.size();
	if((size_t)index >= paths.size() || paths[(size_t)index].size() >= size) return 0;
	strcpy(out, paths[(size_t)index].c_str());
	return (UINT)paths[(size_t)index].size();
}

// ---- files and folders ---------------------------------------------------------------------------------

typedef void *HANDLE;
#define INVALID_HANDLE_VALUE ((HANDLE)(size_t)-1)
#define GENERIC_READ 1
#define FILE_WRITE_ATTRIBUTES 2
#define FILE_SHARE_READ 1
#define FILE_SHARE_WRITE 2
#define OPEN_EXISTING 3
#define FILE_ATTRIBUTE_NORMAL 0
struct FILETIME { DWORD dwLowDateTime, dwHighDateTime; };

// Ditto puts a backslash after a folder's name.
inline std::string local_path(const char *path)
{
	std::string out(path);
	for(size_t i = 0; i < out.size(); i++) if(out[i] == '\\') out[i] = '/';
	return out;
}

inline BOOL CreateDirectory(const TCHAR *path, void *) { return mkdir(local_path(path).c_str(), 0700) == 0; }
inline BOOL DeleteFile(const TCHAR *path) { return unlink(local_path(path).c_str()) == 0; }
inline BOOL PathIsDirectory(const TCHAR *path) { struct stat s; return stat(path, &s) == 0 && S_ISDIR(s.st_mode); }
inline DWORD GetTickCount() { return 0; }

class CFileException
{
public:
	void GetErrorMessage(TCHAR *out, UINT size) { if(size) out[0] = 0; }
};

class CFile
{
public:
	enum { modeRead = 0, modeWrite = 1, modeCreate = 0x1000, typeBinary = 0x8000, shareDenyNone = 0x40 };
	CFile() : m_file(NULL) {}
	~CFile() { Close(); }
	BOOL Open(const TCHAR *path, UINT flags, CFileException * = NULL)
	{
		m_path = local_path(path);
		m_file = fopen(m_path.c_str(), flags & modeWrite ? "wb" : "rb");
		return m_file != NULL;
	}
	ULONGLONG GetLength() const { struct stat s; return stat(m_path.c_str(), &s) == 0 ? (ULONGLONG)s.st_size : 0; }
	UINT Read(void *out, UINT size) { return (UINT)fread(out, 1, size, m_file); }
	void Write(const void *data, UINT size) { fwrite(data, 1, size, m_file); }
	void Close() { if(m_file) fclose(m_file); m_file = NULL; }
	const std::string &path() const { return m_path; }
private:
	FILE *m_file;
	std::string m_path;
};

// 100 ns from 1601 to 1970.
#define FILETIME_1970 116444736000000000ULL
inline BOOL GetFileTime(const CFile &file, FILETIME *, FILETIME *, FILETIME *written)
{
	struct stat s;
	if(stat(file.path().c_str(), &s) != 0) return FALSE;
	ULONGLONG ticks = FILETIME_1970 + (ULONGLONG)s.st_mtime * 10000000ULL;
	written->dwLowDateTime = (DWORD)ticks;
	written->dwHighDateTime = (DWORD)(ticks >> 32);
	return TRUE;
}
// A handle is only ever opened to set a time, so it is the path.
inline HANDLE CreateFile(const TCHAR *path, DWORD, DWORD, void *, DWORD, DWORD, void *) { return strdup(local_path(path).c_str()); }
inline BOOL SetFileTime(HANDLE file, const FILETIME *, const FILETIME *, const FILETIME *written)
{
	ULONGLONG ticks = (ULONGLONG)written->dwHighDateTime << 32 | written->dwLowDateTime;
	struct utimbuf times;
	times.actime = times.modtime = (time_t)((ticks - FILETIME_1970) / 10000000ULL);
	return utime((const char *)file, &times) == 0;
}
// CMd5::CalcMD5FromFile, which is not used here.
inline DWORD GetFileSize(HANDLE, void *) { return 0; }
inline BOOL ReadFile(HANDLE, void *, DWORD, DWORD *, void *) { return FALSE; }
inline BOOL CloseHandle(HANDLE) { return TRUE; }

// ---- strings of the application ------------------------------------------------------------------------

#define STRCPY(a, b) strcpy(a, b)

namespace nsPath
{
// Path.cpp: CPath::GetName, with what shlwapi's PathFindFileName does.
class CPath
{
public:
	CPath(const CString &path) : m_path((const char *)path) {}
	CString GetName() const
	{
		if(!m_path.empty() && m_path[m_path.size() - 1] == '\\') return CString();
		size_t name = 0;
		for(size_t i = 0; i + 1 < m_path.size(); i++)
			if((m_path[i] == '\\' || m_path[i] == '/' || m_path[i] == ':') && m_path[i + 1] != '\\' && m_path[i + 1] != '/') name = i + 1;
		return CString(m_path.substr(name));
	}
private:
	std::string m_path;
};
inline CString ReplaceInvalid(const CString &text, TCHAR with = '_')
{
	std::string out((const char *)text);
	for(size_t i = 0; i < out.size(); i++) if((unsigned char)out[i] < 32 || strchr("\\/:*?\"<>|", out[i])) out[i] = with;
	return CString(out);
}
}

// ---- a clip -----------------------------------------------------------------------------------------------

class CClipFormat
{
public:
	CClipFormat(UINT cfType = 0, HGLOBAL hgData = NULL) : m_cfType(cfType), m_hgData(hgData) {}
	UINT m_cfType;
	HGLOBAL m_hgData;
};

class CClipFormats
{
public:
	void Add(const CClipFormat &format) { m_formats.push_back(format); }
	CClipFormat *FindFormat(UINT cfType)
	{
		for(size_t i = 0; i < m_formats.size(); i++) if(m_formats[i].m_cfType == cfType) return &m_formats[i];
		return NULL;
	}
private:
	std::vector<CClipFormat> m_formats;
};

class CClip
{
public:
	CClipFormats m_Formats;
};

typedef void *POSITION;
class CClipList
{
public:
	~CClipList() { for(size_t i = 0; i < m_clips.size(); i++) delete m_clips[i]; }
	void AddTail(CClip *clip) { m_clips.push_back(clip); }
	INT_PTR GetCount() const { return (INT_PTR)m_clips.size(); }
	POSITION GetHeadPosition() const { return m_clips.empty() ? NULL : (POSITION)1; }
	CClip *GetNext(POSITION &pos) const
	{
		size_t at = (size_t)pos;
		pos = at < m_clips.size() ? (POSITION)(at + 1) : NULL;
		return m_clips[at - 1];
	}
private:
	std::vector<CClip *> m_clips;
};
