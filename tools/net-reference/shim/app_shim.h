// Stand-in for everything Ditto's SendSocket.cpp and RecieveSocket.cpp take from the rest of
// the application (stdafx.h, cp_main.h, Options.h, Misc.h, TextConvert.h, Winsock2.h,
// FileTransferProgressDlg.h): just enough for those two files to compile unchanged and run
// on a Mac or under Linux. build.sh puts one-line headers of those names in front of this.
// What FileSend.cpp and FileRecieve.cpp need besides is in files_shim.h.
//
// What the stand-ins do is what the real things do as far as these two files can tell:
// the options are plain variables, logging and the progress dialog do nothing, strings are
// UTF-8 throughout (Ditto converts its UTF-16 strings to UTF-8 before they are used here).
#pragma once
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <string>
#include <vector>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>

#include <afx.h> // BYTE, DWORD, BOOL, TCHAR, ASSERT (shim/afx.h)

typedef unsigned char UCHAR;
typedef void *LPVOID;
typedef char CHAR;
typedef long INT_PTR;
typedef int SOCKET;
#define SOCKET_ERROR (-1)
#define INVALID_SOCKET (-1)
#define MAX_COMPUTERNAME_LENGTH 15 // winbase.h
#define _T(x) x
inline int WSAGetLastError() { return errno; }

// CString / CStringA: TCHAR is char here, so they are the same class.
class CStringA
{
public:
	CStringA() {}
	CStringA(const char *text) : m_text(text ? text : "") {}
	CStringA(const std::string &text) : m_text(text) {}
	void Empty() { m_text.clear(); }
	int GetLength() const { return (int)m_text.size(); }
	bool IsEmpty() const { return m_text.empty(); }
	const char *GetBuffer() const { return m_text.c_str(); }
	operator const char *() const { return m_text.c_str(); }
	bool operator==(const char *other) const { return m_text == other; }
	bool operator!=(const char *other) const { return m_text != other; }
	bool operator!=(const CStringA &other) const { return m_text != other.m_text; }
	CStringA &operator+=(const CStringA &other) { m_text += other.m_text; return *this; }
	friend CStringA operator+(const CStringA &a, const char *b) { return CStringA(a.m_text + b); }
private:
	std::string m_text;
};
typedef CStringA CString;

class CStringArray
{
public:
	INT_PTR GetSize() const { return (INT_PTR)m_items.size(); }
	INT_PTR GetCount() const { return GetSize(); }
	CString &operator[](INT_PTR index) { return m_items[(size_t)index]; }
	void Add(const CString &item) { m_items.push_back(item); }
private:
	std::vector<CString> m_items;
};

// StrF formats a line for the log, which is not kept here.
template <typename... Args> CString StrF(const TCHAR *, Args &&...) { return CString(); }
inline void LogSendRecieveInfo(const char *) {}

// Options.h
class CGetSetOptions
{
public:
	static CStringA m_csPassword;                 // "Network Password"
	static CStringArray m_csNetworkPasswordArray; // "Receive Passwords"
	static int GetNetworkReadTimeoutMS() { return 30000; }
	static CString GetPath(int);                  // harness_files.cpp: the folder for files
	static BOOL m_checkMd5;                       // "CheckMd5OnFileTransfers"
	static BOOL GetCheckMd5OnFileTransfers() { return m_checkMd5; }
};
#define PATH_REMOTE_FILES 1

// TextConvert.h: the strings are UTF-8 already.
class CTextConvert
{
public:
	static CStringA UnicodeToUTF8(const CString &text) { return text; }
	static CString Utf8ToUnicode(const CStringA &text) { return text; }
	static CString AnsiToUnicode(const CStringA &text) { return text; }
};

// CP_Main.h
class CCP_MainApp
{
public:
	CCP_MainApp() : m_lLastGoodIndexForNextworkPassword(-2), m_bAppExiting(false) {} // as in CP_Main.cpp
	int m_lLastGoodIndexForNextworkPassword; // "long" in Ditto: 32 bits on Windows
	bool m_bAppExiting;
};
extern CCP_MainApp theApp;

// FileTransferProgressDlg.h: only used while files are transferred.
class CFileTransferProgressDlg
{
public:
	CString GetMessage() { return CString(); }
	void SetMessage(CString) {}
	void PumpMessages() {}
	bool Cancelled() { return false; }
	void SetFileMessage(CString) {}
	void SetNumFiles(int) {}
	void StepAllFiles() {}
	void SetSingleFilePos(int) {}
};

// Ditto's encryption library is compiled as it is, with the `long` of this system, so its
// declarations are read here, before `long` changes below. SendSocket.h and RecieveSocket.h
// include it again and find it already there.
#include "Encryption.h"

// `long` is 32 bits in every Windows build of Ditto and 64 bits here. From this point on,
// which is where Ditto's network code starts, it is 32 bits: CSendInfo then has the layout
// the Microsoft compiler gives it (layout.sh), and Ditto's "long" counters behave as on
// Windows.
#define long int
