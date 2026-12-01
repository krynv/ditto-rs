// Stand-in for what Ditto's Clip_ImportExport.cpp, CppSQLite3.cpp and the two export functions of
// ClipIds.cpp take from Windows, MFC and the rest of Ditto: just enough for them to compile
// unchanged and run on a Mac. build.sh puts one-line headers in front of this, under the names
// those files include.
//
// The text is UTF-16 as on Windows: the compiler is told to make wchar_t 16 bits wide, so nothing
// of this system's libraries that takes wchar_t may be called. That includes std::wstring, and
// std::u16string where it searches or compares (it takes the wchar_t functions to be 16 bits wide
// then). What the stand-ins do is what the real things do as far as these files can tell. They
// never free anything.
#pragma once
#include <cstdlib>
#include <regex>
#include <stdarg.h>
#include <stdio.h>
#include <string>
#include <string.h>
#include <vector>

// ---- Windows -----------------------------------------------------------------------------------

typedef unsigned char BYTE;
typedef unsigned short WORD, CLIPFORMAT;
typedef unsigned int DWORD, UINT, ULONG; // 32 bits, as on Windows
typedef int BOOL;
typedef long INT_PTR; // as wide as a pointer
typedef unsigned long SIZE_T;
typedef wchar_t TCHAR;
typedef const wchar_t *LPCTSTR;
typedef void *LPVOID, *HWND, *HMODULE, *HGLOBAL;
#define TRUE 1
#define FALSE 0
#define WIDE(x) L##x
#define _T(x) WIDE(x)
#define ASSERT(x) ((void)0) // what MFC's is in a release build

static_assert(sizeof(wchar_t) == 2, "compile with -fshort-wchar");

inline size_t wide_length(const wchar_t *text)
{
	size_t length = 0;
	while (text[length]) length++;
	return length;
}
inline int wide_compare(const wchar_t *a, const wchar_t *b)
{
	while (*a && *a == *b) a++, b++;
	return (int)*a - (int)*b;
}
inline int wide_to_int(const wchar_t *text)
{
	std::string digits;
	while (*text) digits += (char)*text++;
	return atoi(digits.c_str());
}
inline std::u16string wide_text(const wchar_t *text) { return std::u16string((const char16_t *)text, wide_length(text)); }
// %d and %s are all that is used.
std::u16string wide_format(const wchar_t *format, va_list args);

// UnicodeMacros.h
#define STRCMP(a, b) wide_compare(a, b)
#define ATOI(a) wide_to_int(a)
inline void SPRINTF(wchar_t *out, const wchar_t *format, ...)
{
	va_list args;
	va_start(args, format);
	std::u16string text = wide_format(format, args);
	va_end(args);
	memcpy(out, text.c_str(), (text.size() + 1) * sizeof(wchar_t));
}
#define swprintf SPRINTF // the Microsoft compiler's, without a length

inline HMODULE LoadLibrary(const TCHAR *) { return 0; }
inline void *GetProcAddress(HMODULE, const char *) { return 0; }
inline BOOL FreeLibrary(HMODULE) { return FALSE; }
inline void OutputDebugStringA(const char *) {}

// Global memory: a block that knows its size.
HGLOBAL NewGlobalP(LPVOID data, SIZE_T length);
LPVOID GlobalLock(HGLOBAL block);
void GlobalUnlock(HGLOBAL block);
SIZE_T GlobalSize(HGLOBAL block);

// The clipboard: what is put there is written down (harness.cpp).
BOOL OpenClipboard(HWND window);
BOOL EmptyClipboard();
HGLOBAL SetClipboardData(UINT format, HGLOBAL data);
BOOL CloseClipboard();
UINT RegisterClipboardFormat(const wchar_t *name);
int GetClipboardFormatName(UINT format, wchar_t *name, int size);

// winuser.h
enum
{
	CF_TEXT = 1, CF_BITMAP = 2, CF_METAFILEPICT = 3, CF_SYLK = 4, CF_DIF = 5, CF_TIFF = 6, CF_OEMTEXT = 7, CF_DIB = 8, CF_PALETTE = 9,
	CF_PENDATA = 10, CF_RIFF = 11, CF_WAVE = 12, CF_UNICODETEXT = 13, CF_ENHMETAFILE = 14, CF_HDROP = 15, CF_LOCALE = 16, CF_DIBV5 = 17,
	CF_OWNERDISPLAY = 0x80, CF_DSPTEXT = 0x81, CF_DSPBITMAP = 0x82, CF_DSPMETAFILEPICT = 0x83, CF_DSPENHMETAFILE = 0x8E
};

// ---- MFC ---------------------------------------------------------------------------------------

#define AfxIsValidString(x) true

// CString and CStringA. MFC's are one pointer, which is how Ditto can pass them where "%s" wants
// a pointer. So are these: text is never changed in place, and never freed.
template <typename C> class StringOf
{
public:
	typedef typename std::conditional<sizeof(C) == 1, char, char16_t>::type Unit;
	typedef std::basic_string<Unit> Text;

	StringOf() : m_text(keep(Text())) {}
	StringOf(const C *text) : m_text(text) { m_text = keep(this->text()); }
	StringOf(const C *text, int length) : m_text(keep(Text((const Unit *)text, (size_t)length))) {}
	StringOf(const Text &text) : m_text(keep(text)) {}
	// A CString made of plain text: "ERROR".
	template <typename D = C, typename = typename std::enable_if<sizeof(D) != 1>::type>
	StringOf(const char *text) : m_text(keep(Text(text, text + strlen(text)))) {}

	operator const C *() const { return m_text; }
	Text text() const { return Text((const Unit *)m_text, length()); }
	int GetLength() const { return (int)length(); }
	BOOL IsEmpty() const { return *m_text == 0; }
	void operator+=(const StringOf &more) { m_text = keep(text() + more.text()); }
	void Replace(const C *from, const C *to)
	{
		const StringOf with(to);
		const size_t length = StringOf(from).length();
		Text all;
		for (const C *at = m_text; *at;)
		{
			size_t same = 0;
			while (same < length && at[same] == from[same]) same++;
			if (same == length) { all += with.text(); at += length; }
			else all += (Unit)*at++;
		}
		m_text = keep(all);
	}
	void Format(const C *format, ...)
	{
		va_list args;
		va_start(args, format);
		FormatV(format, args);
		va_end(args);
	}
	void FormatV(const C *format, va_list args) { m_text = keep(formatted(format, args)); }
	C *GetBuffer(int length)
	{
		Text all = text();
		if ((int)all.size() < length) all.resize((size_t)length);
		m_text = keep(all);
		return (C *)m_text;
	}
	C *GetBufferSetLength(int length) { return GetBuffer(length); }
	void ReleaseBuffer() {}

private:
	size_t length() const
	{
		size_t length = 0;
		while (m_text[length]) length++;
		return length;
	}
	static const C *keep(const Text &text)
	{
		C *copy = (C *)calloc(text.size() + 1, sizeof(C));
		memcpy(copy, text.data(), text.size() * sizeof(C));
		return copy;
	}
	static std::string formatted(const char *, va_list) { return std::string(); } // only for the log
	static std::u16string formatted(const wchar_t *format, va_list args) { return wide_format(format, args); }

	const C *m_text;
};
typedef StringOf<wchar_t> CString, CStringW;
typedef StringOf<char> CStringA;

// Only asked whether a database is encrypted, which nothing here does.
class CFileException {};
class CFile
{
public:
	enum { modeRead, shareDenyNone };
	bool Open(const CString &, int, CFileException *) { return false; }
	int GetLength() { return 0; }
	void Read(char *, int) {}
	void Close() {}
};

// ---- Ditto -------------------------------------------------------------------------------------

// Misc.h
#define Log(text) ((void)0)
#define CATCH_SQLITE_EXCEPTION catch (CppSQLite3Exception &e) { sqlite_failed(e.errorCode()); }
#define CATCH_SQLITE_EXCEPTION_AND_RETURN(value) catch (CppSQLite3Exception &e) { sqlite_failed(e.errorCode()); return value; }
void sqlite_failed(int code);
CLIPFORMAT GetFormatID(LPCTSTR name); // both from Ditto's Misc.cpp
CString GetFormatName(CLIPFORMAT format);
BOOL FileExists(const CString &path);
BOOL DeleteFile(const CString &path);

// Clip.h: as far as the import and export of a clip go.
class CClipFormat
{
public:
	CClipFormat() : m_cfType(0), m_hgData(0) {}
	CStringA GetAsCStringA() { return CStringA((char *)GlobalLock(m_hgData), (int)GlobalSize(m_hgData) - 1); }
	CString GetAsCString() { return CString((wchar_t *)GlobalLock(m_hgData), ((int)GlobalSize(m_hgData) / (int)sizeof(wchar_t)) - 1); }
	CLIPFORMAT m_cfType;
	HGLOBAL m_hgData;
};

class CClipFormats
{
public:
	INT_PTR GetSize() { return (INT_PTR)m_items.size(); }
	CClipFormat &ElementAt(INT_PTR index) { return m_items[(size_t)index]; }
	void Add(CClipFormat &format) { m_items.push_back(format); }
	void RemoveAt(INT_PTR index) { m_items.erase(m_items.begin() + index); }
	void RemoveAll() { m_items.clear(); }
private:
	std::vector<CClipFormat> m_items;
};

// What the history does is written down or made up by harness.cpp.
class CClip
{
public:
	CClip() : m_id(-1) {}
	void Clear() { m_id = -1; m_Desc = CString(); m_Formats.RemoveAll(); }
	BOOL LoadMainTable(int id);
	bool LoadFormats(int id);
	void MakeLatestOrder() {}
	bool AddToDB(bool checkForDuplicates);
	int m_id;
	CString m_Desc;
	CClipFormats m_Formats;
};

class CCP_MainApp
{
public:
	void RefreshView() {}
	HWND m_MainhWnd;
};
extern CCP_MainApp theApp;
