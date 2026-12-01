// A small program around Ditto's own code for exported clips (see build.sh):
//
//   harness export <list> <file.dto>   CClipIDs::Export, with the clips of a list
//   harness import <file.dto>          ImportFromSqliteDB to the history: what is added to it
//   harness clipboard <file.dto>       ImportFromSqliteDB to the clipboard: what is put there
//
// A list is text, one thing to a line, with tabs in between:
//
//   clip <description>                 UTF-8; \n stands for a line break, \\ for a backslash
//   format <name> <file>               a format of that clip and the file that holds its bytes
//
// What comes out has the same form, with the size and the CRC-32 of the bytes in place of the file.
// "failed" is added where Ditto would have told the user that something went wrong.
#include <app_shim.h>
#include "sqlite/CppSQLite3.h"
#include "Clip_ImportExport.h"
#include "zlib.h"

#include <fstream>
#include <iterator>

CCP_MainApp theApp;

// ---- text ----------------------------------------------------------------------------------------

static std::u16string widen(const std::string &utf8)
{
	std::u16string out;
	for (size_t i = 0; i < utf8.size();)
	{
		unsigned char c = (unsigned char)utf8[i];
		int more = c < 0x80 ? 0 : c < 0xE0 ? 1 : c < 0xF0 ? 2 : 3;
		unsigned code = more == 0 ? c : c & (0x3F >> more);
		for (int k = 1; k <= more; k++) code = code << 6 | ((unsigned char)utf8[i + (size_t)k] & 0x3F);
		if (code >= 0x10000)
		{
			out += (char16_t)(0xD800 + ((code - 0x10000) >> 10));
			code = 0xDC00 + ((code - 0x10000) & 0x3FF);
		}
		out += (char16_t)code;
		i += (size_t)more + 1;
	}
	return out;
}

static std::string narrow(const wchar_t *text)
{
	std::string out;
	for (; *text; text++)
	{
		unsigned code = (unsigned short)*text;
		if (code >= 0xD800 && code < 0xDC00 && text[1])
		{
			code = 0x10000 + ((code - 0xD800) << 10) + ((unsigned short)text[1] - 0xDC00);
			text++;
		}
		if (code < 0x80) out += (char)code;
		else if (code < 0x800) { out += (char)(0xC0 | code >> 6); out += (char)(0x80 | (code & 0x3F)); }
		else if (code < 0x10000) { out += (char)(0xE0 | code >> 12); out += (char)(0x80 | (code >> 6 & 0x3F)); out += (char)(0x80 | (code & 0x3F)); }
		else { out += (char)(0xF0 | code >> 18); out += (char)(0x80 | (code >> 12 & 0x3F)); out += (char)(0x80 | (code >> 6 & 0x3F)); out += (char)(0x80 | (code & 0x3F)); }
	}
	return out;
}

static std::string escaped(const std::string &text)
{
	std::string out;
	for (char c : text) c == '\n' ? out += "\\n" : c == '\r' ? out += "\\r" : c == '\\' ? out += "\\\\" : out += c;
	return out;
}

static std::string unescaped(const std::string &text)
{
	std::string out;
	for (size_t i = 0; i < text.size(); i++)
	{
		if (text[i] != '\\' || i + 1 == text.size()) { out += text[i]; continue; }
		char c = text[++i];
		out += c == 'n' ? '\n' : c == 'r' ? '\r' : c;
	}
	return out;
}

std::u16string wide_format(const wchar_t *format, va_list args)
{
	std::u16string out;
	for (; *format; format++)
	{
		if (format[0] == '%' && format[1] == 'd') { out += widen(std::to_string(va_arg(args, int))); format++; }
		else if (format[0] == '%' && format[1] == 's') { out += wide_text(va_arg(args, const wchar_t *)); format++; }
		else out += (char16_t)*format;
	}
	return out;
}

// ---- Windows ---------------------------------------------------------------------------------------

struct Block { SIZE_T size; BYTE bytes[1]; };

HGLOBAL NewGlobalP(LPVOID data, SIZE_T length)
{
	Block *block = (Block *)calloc(1, sizeof(Block) + length);
	block->size = length;
	memcpy(block->bytes, data, length);
	return block;
}
LPVOID GlobalLock(HGLOBAL block) { return block ? ((Block *)block)->bytes : 0; }
void GlobalUnlock(HGLOBAL) {}
SIZE_T GlobalSize(HGLOBAL block) { return block ? ((Block *)block)->size : 0; }

static std::vector<const wchar_t *> registered;

UINT RegisterClipboardFormat(const wchar_t *name)
{
	for (size_t i = 0; i < registered.size(); i++)
		if (wide_compare(registered[i], name) == 0) return (UINT)(0xC000 + i);
	registered.push_back(CString(name));
	return (UINT)(0xC000 + registered.size() - 1);
}

int GetClipboardFormatName(UINT format, wchar_t *name, int size)
{
	name[0] = 0;
	if (format < 0xC000 || format - 0xC000 >= registered.size()) return 0;
	const wchar_t *found = registered[format - 0xC000];
	size_t length = wide_length(found) < (size_t)size ? wide_length(found) : (size_t)size - 1;
	memcpy(name, found, length * sizeof(wchar_t));
	name[length] = 0;
	return (int)length;
}

static void write_down(CLIPFORMAT type, HGLOBAL data)
{
	printf("format\t%s\t%lu\t%08x\n", narrow(GetFormatName(type)).c_str(), GlobalSize(data), crc32(0, (const Bytef *)GlobalLock(data), (uInt)GlobalSize(data)));
}

static std::string clipboard_text;

BOOL OpenClipboard(HWND) { return TRUE; }
BOOL EmptyClipboard() { printf("clipboard\n"); return TRUE; }
HGLOBAL SetClipboardData(UINT format, HGLOBAL data)
{
	write_down((CLIPFORMAT)format, data);
	// With whatever is behind the last whole character left away.
	if (format == CF_UNICODETEXT) clipboard_text = narrow(CString((wchar_t *)GlobalLock(data), (int)(GlobalSize(data) / sizeof(wchar_t))));
	return data;
}
BOOL CloseClipboard() { return TRUE; }

// ---- Ditto -----------------------------------------------------------------------------------------

void sqlite_failed(int code) { printf("failed\tSQLite error %d\n", code); }
BOOL FileExists(const CString &path) { return std::ifstream(narrow(path)).good(); }
BOOL DeleteFile(const CString &path) { return remove(narrow(path).c_str()) == 0; }

struct Listed { std::string description; std::vector<std::pair<std::string, std::vector<char>>> formats; };
static std::vector<Listed> listed;

BOOL CClip::LoadMainTable(int id)
{
	m_id = id;
	m_Desc = CString(widen(listed[(size_t)id].description));
	return TRUE;
}

bool CClip::LoadFormats(int id)
{
	m_Formats.RemoveAll();
	for (auto &format : listed[(size_t)id].formats)
	{
		CClipFormat loaded;
		loaded.m_cfType = GetFormatID(CString(widen(format.first)));
		loaded.m_hgData = NewGlobalP(format.second.data(), format.second.size());
		m_Formats.Add(loaded);
	}
	return m_Formats.GetSize() > 0;
}

bool CClip::AddToDB(bool)
{
	printf("clip\t%s\n", escaped(narrow(m_Desc)).c_str());
	for (INT_PTR i = 0; i < m_Formats.GetSize(); i++) write_down(m_Formats.ElementAt(i).m_cfType, m_Formats.ElementAt(i).m_hgData);
	return true;
}

// ClipIds.h, as far as the export goes.
class CClipIDs
{
public:
	INT_PTR GetSize() { return (INT_PTR)listed.size(); }
	int ElementAt(int index) { return index; }
	BOOL CreateExportSqliteDB(CppSQLite3DB &db);
	BOOL Export(CString csFilePath);
};

// Cut out of Ditto's ClipIds.cpp and Misc.cpp by build.sh.
#include "ClipIds_export.inc"
#include "Misc_formats.inc"

// ---- the commands ----------------------------------------------------------------------------------

static void read_list(const char *path)
{
	std::ifstream in(path);
	std::string line;
	while (std::getline(in, line))
	{
		size_t tab = line.find('\t');
		std::string what = line.substr(0, tab), rest = tab == std::string::npos ? "" : line.substr(tab + 1);
		if (what == "clip")
		{
			listed.push_back({ unescaped(rest), {} });
		}
		else if (what == "format" && !listed.empty())
		{
			size_t second = rest.find('\t');
			std::ifstream data(rest.substr(second + 1), std::ios::binary);
			listed.back().formats.push_back({ rest.substr(0, second), std::vector<char>(std::istreambuf_iterator<char>(data), std::istreambuf_iterator<char>()) });
		}
	}
}

int main(int argc, char **argv)
{
	std::string command = argc > 1 ? argv[1] : "";
	if (command == "export" && argc == 4)
	{
		read_list(argv[2]);
		return CClipIDs().Export(CString(widen(argv[3]))) ? 0 : 1;
	}
	if ((command == "import" || command == "clipboard") && argc == 3)
	{
		bool toClipboard = command == "clipboard";
		try
		{
			// As in CP_Main.cpp: ImportClips, and InitInstance for a file on the command line.
			CppSQLite3DB db;
			db.open(CString(widen(argv[2])));
			CClip_ImportExport clip;
			if (!clip.ImportFromSqliteDB(db, !toClipboard, toClipboard)) printf("failed\n");
			if (toClipboard) printf("text\t%s\n", escaped(clipboard_text).c_str());
		}
		catch (CppSQLite3Exception &e)
		{
			sqlite_failed(e.errorCode());
		}
		return 0;
	}
	fprintf(stderr, "usage: harness export <list> <file.dto> | import <file.dto> | clipboard <file.dto>\n");
	return 2;
}
