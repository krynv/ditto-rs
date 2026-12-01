// The commands of the harness that use a socket. Here Ditto's own socket classes do the
// sending and the receiving: SendSocket.cpp and RecieveSocket.cpp are compiled as they are
// (see build.sh), and with them CEncryption and CSendInfo. Written here, with the source
// lines quoted: what CClient (Client.cpp) and CServer (Server.cpp) do around those classes.
//
//   harness net-send <port> <password> <ownPort> <computer> <ip>
//           { clip <desc> <manual> { fmt <formatName> <file> }... }...
//       Connect to 127.0.0.1:<port> and send the clips, as a Ditto client does. Every message
//       is encrypted with fresh random bytes.
//   harness net-recv <password>[,<receive password>...]
//       Listen on a free port of 127.0.0.1, print "listening <port>", take one connection the
//       way a Ditto server does and print what it keeps (the lines of session-recv).
//
// Both commands stay on 127.0.0.1: they are for checking Ditto-RS on the same computer.
#include <signal.h>
#include "harness.h"
#include <files_shim.h>    // what Ditto's source files get from stdafx.h and the application's headers
#include "SendSocket.h"    // Ditto's own
#include "RecieveSocket.h" // Ditto's own

// From here on `long` is 32 bits, as in Ditto's Windows builds (shim/app_shim.h), so the
// record is the one the Microsoft compiler lays out (layout.sh).
static_assert(sizeof(long) == 4, "long");
static_assert(sizeof(CSendInfo) == 360, "sizeof(CSendInfo)");
static_assert(offsetof(CSendInfo, m_cDesc) == 48, "m_cDesc");
static_assert(offsetof(CSendInfo, m_lParameter1) == 300, "m_lParameter1");
static_assert(offsetof(CSendInfo, m_respondPort) == 342, "m_respondPort");

// What the two socket files take from the application (see shim/app_shim.h).
CStringA CGetSetOptions::m_csPassword;
CStringArray CGetSetOptions::m_csNetworkPasswordArray;
CCP_MainApp theApp;

// Random bytes for the next message CEncryption makes (it draws 64 per message).
static void fresh_random()
{
	static unsigned char bytes[64];
	FILE *f = fopen("/dev/urandom", "rb");
	bool ok = f && fread(bytes, 1, sizeof(bytes), f) == sizeof(bytes);
	if(f) fclose(f);
	if(!ok) { fprintf(stderr, "cannot read /dev/urandom\n"); exit(2); }
	shim_set_random(bytes, sizeof(bytes));
}

// A field of CSendInfo as text, whether or not it ends in a zero.
static std::string text(const char *field, size_t size) { return std::string(field, strnlen(field, size)); }

// ---- the sending side: CClient ------------------------------------------------------------

class Client
{
public:
	SOCKET m_Connection;
	int m_connectionPort;
	int m_lPort; // CGetSetOptions::m_lPort
	CSendSocket m_SendSocket;

	Client() : m_Connection(0), m_connectionPort(0), m_lPort(23443) {}

	// CClient::OpenConnection, always to this computer
	BOOL OpenConnection(int port)
	{
		struct sockaddr_in server;
		m_Connection = socket(AF_INET,SOCK_STREAM,IPPROTO_TCP);
		if(m_Connection == INVALID_SOCKET)
		{
			m_Connection = 0;
			return FALSE;
		}
		m_connectionPort = port;

		memset(&server, 0, sizeof(server));
		server.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
		server.sin_family = AF_INET;
		server.sin_port = htons((unsigned short)m_connectionPort);
		if(connect(m_Connection, (struct sockaddr*)&server, sizeof(server)))
		{
			close(m_Connection); // closesocket
			m_Connection = 0;
			return FALSE;
		}
		return TRUE;
	}

	// CClient::SendItem
	BOOL SendItem(const char *computer, const char *ip, const char *desc, bool manualSend, const std::vector<Format> &formats)
	{
		CSendInfo Info;

		Info.m_manualSend = manualSend;

		////only send a response port if it's different than the default
		if (m_lPort != 23443 || m_connectionPort != 23443)
		{
			Info.m_respondPort = m_lPort;
		}

		//Send all text over as UTF-8
		strncpy(Info.m_cComputerName, computer, sizeof(Info.m_cComputerName));
		strncpy(Info.m_cIP, ip, sizeof(Info.m_cIP));
		strncpy(Info.m_cDesc, desc, sizeof(Info.m_cDesc));

		Info.m_cDesc[sizeof(Info.m_cDesc)-1] = 0;
		Info.m_cComputerName[sizeof(Info.m_cComputerName)-1] = 0;
		Info.m_cIP[sizeof(Info.m_cIP)-1] = 0;

		m_SendSocket.SetSocket(m_Connection);

		fresh_random();
		if(m_SendSocket.SendCSendData(Info, MyEnums::START) == FALSE)
			return FALSE;

		//For each data type
		for(size_t i = 0; i < formats.size(); i++)
		{
			SendClipFormat(formats[i]);
		}

		fresh_random();
		if(m_SendSocket.SendCSendData(Info, MyEnums::END) == FALSE)
			return FALSE;

		return TRUE;
	}

	// CClient::SendClipFormat
	BOOL SendClipFormat(const Format &format)
	{
		CSendInfo Info;
		const unsigned char *pvData = format.data.data();
		INT_PTR length = (INT_PTR)format.data.size();
		UCHAR* pOutput = NULL;
		int nLenOutput = 0;
		BOOL bRet = FALSE;

		if(m_SendSocket.m_pEncryptor)
		{
			fresh_random();
			if(m_SendSocket.m_pEncryptor->Encrypt((UCHAR*)pvData, (int)length, CGetSetOptions::m_csPassword, pOutput, nLenOutput))
			{
				Info.m_lParameter1 = nLenOutput;

				//Send over as UTF-8
				strncpy(Info.m_cDesc, format.name.c_str(), sizeof(Info.m_cDesc));
				Info.m_cDesc[sizeof(Info.m_cDesc)-1] = 0;

				fresh_random();
				if(m_SendSocket.SendCSendData(Info, MyEnums::DATA_START) == FALSE)
					return FALSE;

				m_SendSocket.SendExactSize((char*)pOutput, nLenOutput, false);

				m_SendSocket.m_pEncryptor->FreeBuffer(pOutput);

				bRet = TRUE;
			}
			else
			{
				return FALSE; // "Failed to encrypt data"
			}
		}

		fresh_random();
		if(m_SendSocket.SendCSendData(Info, MyEnums::DATA_END) == FALSE)
			return FALSE;

		return bRet;
	}

	// CClient::CloseConnection. Ditto does not look at whether EXIT could be sent; this
	// passes it on, so that the harness can say so.
	BOOL CloseConnection()
	{
		BOOL sent = TRUE;
		if(m_Connection != 0)
		{
			CSendInfo Info;
			fresh_random();
			sent = m_SendSocket.SendCSendData(Info, MyEnums::EXIT);

			close(m_Connection); // closesocket

			m_Connection = 0;
		}

		return sent;
	}
};

static int net_send(int argc, char **argv)
{
	if(argc < 7) return 2;
	struct OneClip { std::string desc; bool manual; std::vector<Format> formats; };
	std::vector<OneClip> clips;
	int i = 7;
	while(i < argc)
	{
		if(strcmp(argv[i], "clip") != 0 || i + 2 >= argc) { fprintf(stderr, "expected: clip <desc> <manual>\n"); return 2; }
		OneClip clip;
		clip.desc = argv[i + 1];
		clip.manual = atoi(argv[i + 2]) != 0;
		i += 3;
		while(i < argc && strcmp(argv[i], "fmt") == 0)
		{
			if(i + 2 >= argc) { fprintf(stderr, "expected: fmt <formatName> <file>\n"); return 2; }
			Format format;
			format.name = argv[i + 1];
			if(!read_file(argv[i + 2], format.data)) { fprintf(stderr, "cannot read %s\n", argv[i + 2]); return 2; }
			clip.formats.push_back(format);
			i += 3;
		}
		clips.push_back(clip);
	}

	CGetSetOptions::m_csPassword = argv[3];
	Client client;
	client.m_lPort = atoi(argv[4]);
	const char *computer = argv[5], *ip = argv[6];

	// SendClientThread: OpenConnection, SendItem for every clip, then (in ~CClient) CloseConnection
	if(client.OpenConnection(atoi(argv[2])) == FALSE) { fprintf(stderr, "ERROR opening connection\n"); return 1; }
	for(size_t c = 0; c < clips.size(); c++)
	{
		if(client.SendItem(computer, ip, clips[c].desc.c_str(), clips[c].manual, clips[c].formats) == FALSE)
		{
			fprintf(stderr, "ERROR SendItem Failed\n");
			client.CloseConnection();
			return 1;
		}
	}
	if(client.CloseConnection() == FALSE) { fprintf(stderr, "EXIT could not be sent\n"); return 1; }
	printf("sent %zu\n", clips.size());
	return 0;
}

// ---- the receiving side: CServer ----------------------------------------------------------

static int net_recv(int argc, char **argv)
{
	if(argc != 3) return 2;
	// The first password is "Network Password", the others are the "Receive Passwords".
	{
		std::string all = argv[2];
		size_t start = 0;
		bool first = true;
		while(true)
		{
			size_t comma = all.find(',', start);
			std::string one = all.substr(start, comma == std::string::npos ? std::string::npos : comma - start);
			if(first) CGetSetOptions::m_csPassword = one.c_str();
			else CGetSetOptions::m_csNetworkPasswordArray.Add(one.c_str());
			first = false;
			if(comma == std::string::npos) break;
			start = comma + 1;
		}
	}

	// MTServerThread, on this computer only and on any free port
	sockaddr_in local;
	memset(&local, 0, sizeof(local));
	local.sin_family = AF_INET;
	local.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	local.sin_port = 0;
	SOCKET sSocket = socket(AF_INET, SOCK_STREAM, 0);
	if(sSocket == INVALID_SOCKET) { fprintf(stderr, "ERROR - socket\n"); return 2; }
	if(bind(sSocket,(sockaddr*)&local,sizeof(local))!=0) { fprintf(stderr, "ERROR - bind\n"); return 2; }
	if(listen(sSocket,10)!=0) { fprintf(stderr, "ERROR - listen\n"); return 2; }
	socklen_t locallen = sizeof(local);
	if(getsockname(sSocket, (sockaddr*)&local, &locallen) != 0) { fprintf(stderr, "ERROR - getsockname\n"); return 2; }
	printf("listening %d\n", (int)ntohs(local.sin_port));
	fflush(stdout);

	// One connection, and not waiting for it for ever.
	{
		fd_set readset;
		FD_ZERO(&readset);
		FD_SET(sSocket, &readset);
		struct timeval tv;
		tv.tv_sec = 30;
		tv.tv_usec = 0;
		if(select(sSocket + 1, &readset, NULL, NULL, &tv) <= 0) { printf("nobody connected\n"); close(sSocket); return 1; }
	}
	sockaddr_in from;
	socklen_t fromlen = sizeof(from);
	SOCKET accepted = accept(sSocket, (struct sockaddr*)&from, &fromlen);
	close(sSocket);
	if(accepted == INVALID_SOCKET) { fprintf(stderr, "ERROR - accept\n"); return 2; }

	std::vector<Clip> list; // m_pClipList
	Clip clip;              // m_pClip
	bool haveClip = false;
	Format cf;              // m_cf
	bool haveData = false;  // m_cf.m_hgData
	bool committed = false;

	// CServer::RunThread
	CRecieveSocket m_Sock;
	m_Sock.SetSocket(accepted);
	CSendInfo info;
	bool bBreak = false;

	while(true)
	{
		if(m_Sock.RecieveCSendInfo(&info) == FALSE)
		{
			printf("stopped: no CSendInfo could be read\n");
			break;
		}

		switch(info.m_Type)
		{
		case MyEnums::START: // OnStart. The address printed is the one in the record.
			clip = Clip();
			clip.desc = text(info.m_cDesc, sizeof(info.m_cDesc));
			clip.computer = text(info.m_cComputerName, sizeof(info.m_cComputerName));
			clip.ip = text(info.m_cIP, sizeof(info.m_cIP));
			clip.manual = info.m_manualSend;
			clip.respondPort = info.m_respondPort;
			haveClip = true;
			break;

		case MyEnums::DATA_START: // OnDataStart
			{
				cf = Format();
				cf.name = text(info.m_cDesc, sizeof(info.m_cDesc));
				haveData = false;

				long lInSize = info.m_lParameter1;
				long lOutSize = 0;

				// Not in Ditto, which asks for whatever size the record names.
				if(lInSize <= 0 || lInSize > 256 * 1024 * 1024) { printf("stopped: a format of %d bytes\n", lInSize); bBreak = true; break; }

				LPVOID lpData = m_Sock.ReceiveEncryptedData(lInSize, lOutSize);

				if(lpData && lOutSize > 0)
				{
					cf.data.assign((unsigned char *)lpData, (unsigned char *)lpData + lOutSize);
					haveData = true;

					m_Sock.FreeDecryptedData();
				}
			}
			break;

		case MyEnums::DATA_END: // OnDataEnd: "if(m_pClip && m_cf.m_hgData)"
			if(haveClip && haveData) { clip.formats.push_back(cf); haveData = false; }
			else printf("note: DATA_END without data\n");
			break;

		case MyEnums::END: // OnEnd
			list.push_back(clip);
			haveClip = false;
			break;

		case MyEnums::EXIT: // OnExit: "if(m_pClipList && m_pClipList->GetCount() > 0)" the clips are posted to the main window
			committed = !list.empty();
			bBreak = true;
			break;

		case MyEnums::REQUEST_FILES: // OnRequestFiles sends the files; that is not done here
			printf("note: REQUEST_FILES\n");
			list.clear();
			break;

		default:
			printf("stopped: unknown action type %d\n", (int)info.m_Type);
			bBreak = true;
		}

		if(bBreak)
			break;
	}

	close(m_Sock.GetSocket()); // CServer::~CServer: closesocket

	if(!committed) { printf("kept nothing\n"); return 1; }
	print_kept(list);
	return 0;
}

int net_main(int argc, char **argv)
{
	signal(SIGPIPE, SIG_IGN); // a send to a closed connection fails, as on Windows, and does not end the program
	if(strcmp(argv[1], "net-send") == 0) return net_send(argc, argv);
	return net_recv(argc, argv);
}
