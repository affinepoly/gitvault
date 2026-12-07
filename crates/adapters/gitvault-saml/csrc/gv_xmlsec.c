/*
 * A small, closed wrapper around libxmlsec1 (OpenSSL backend) for SAML
 * signatures. Rust calls only the functions declared at the end of this
 * file; nothing else of libxml2 or xmlsec is exposed.
 *
 * Verification (gv_xmlsec_verify):
 * - the document is parsed without network access, entity substitution or
 *   DTD loading, and refused when it has any DOCTYPE;
 * - the signed node is named by the caller (the root, or the root's one
 *   child with a given local name and namespace), its `ID` attribute must
 *   be unique in the document and is the only ID registered;
 * - the node must have exactly one ds:Signature child, with exactly one
 *   Reference, whose URI is "#" + that ID;
 * - the key is the caller's certificate (KeyInfo in the message is
 *   ignored: no keys manager is configured);
 * - only the listed canonicalization, enveloped-signature, digest and
 *   signature algorithms are enabled; reference URIs must be same-document;
 * - on success the canonical bytes that were digested (the referenced
 *   node, Signature removed) are returned: the caller reads values only
 *   from them.
 *
 * Signing (gv_xmlsec_sign) exists for test identity providers and signs
 * the node with the given ID using an enveloped, exclusive-c14n signature.
 */

#include <stdlib.h>
#include <string.h>
#include <pthread.h>

#include <libxml/parser.h>
#include <libxml/tree.h>
#include <libxml/valid.h>

#include <xmlsec/xmlsec.h>
#include <xmlsec/xmltree.h>
#include <xmlsec/xmldsig.h>
#include <xmlsec/templates.h>
#include <xmlsec/transforms.h>
#include <xmlsec/errors.h>
#include <xmlsec/crypto.h>

#define GV_OK 0
#define GV_ERR_INIT 1
#define GV_ERR_PARSE 2
#define GV_ERR_DTD 3
#define GV_ERR_STRUCTURE 4
#define GV_ERR_ID 5
#define GV_ERR_KEY 6
#define GV_ERR_SIGNATURE 7
#define GV_ERR_REFERENCE 8
#define GV_ERR_ALLOC 9
#define GV_ERR_ALGORITHM 10

static const xmlChar DSIG_NS[] = "http://www.w3.org/2000/09/xmldsig#";

static pthread_once_t gv_once = PTHREAD_ONCE_INIT;
static int gv_init_status = -1;

/* xmlsec and libxml2 report errors through these; the shim reports its own
 * codes instead, so the library output is dropped. */
static void gv_silent_xmlsec(const char *file, int line, const char *func, const char *obj, const char *subj,
                             int reason, const char *msg) {
    (void)file; (void)line; (void)func; (void)obj; (void)subj; (void)reason; (void)msg;
}

static void gv_silent_xml(void *ctx, const char *msg, ...) {
    (void)ctx; (void)msg;
}

static void gv_init_once(void) {
    xmlInitParser();
    xmlSetGenericErrorFunc(NULL, gv_silent_xml);
    xmlSecErrorsSetCallback(gv_silent_xmlsec);
    if (xmlSecInit() < 0) return;
    if (xmlSecCheckVersion() != 1) return;
    if (xmlSecCryptoAppInit(NULL) < 0) return;
    if (xmlSecCryptoInit() < 0) return;
    gv_init_status = 0;
}

int gv_xmlsec_init(void) {
    pthread_once(&gv_once, gv_init_once);
    return gv_init_status == 0 ? GV_OK : GV_ERR_INIT;
}

/* No network, no entity substitution, no DTD loading or defaulted
 * attributes, no error output. */
static xmlDocPtr gv_parse(const char *xml, int len, int *err) {
    xmlSetGenericErrorFunc(NULL, gv_silent_xml);
    xmlDocPtr doc = xmlReadMemory(xml, len, "message.xml", NULL,
                                  XML_PARSE_NONET | XML_PARSE_NOERROR | XML_PARSE_NOWARNING | XML_PARSE_NOCDATA);
    if (doc == NULL) {
        *err = GV_ERR_PARSE;
        return NULL;
    }
    if (doc->intSubset != NULL || doc->extSubset != NULL) {
        xmlFreeDoc(doc);
        *err = GV_ERR_DTD;
        return NULL;
    }
    if (xmlDocGetRootElement(doc) == NULL) {
        xmlFreeDoc(doc);
        *err = GV_ERR_PARSE;
        return NULL;
    }
    return doc;
}

static int gv_is(xmlNodePtr n, const char *name, const char *ns) {
    return n != NULL && n->type == XML_ELEMENT_NODE && n->ns != NULL && xmlStrEqual(n->name, BAD_CAST name)
        && xmlStrEqual(n->ns->href, BAD_CAST ns);
}

/* Counts the `ID` attributes (no namespace) equal to `id` and the xml:id
 * attributes equal to it, over the whole tree. */
static int gv_count_id(xmlNodePtr n, const xmlChar *id) {
    int count = 0;
    for (; n != NULL; n = n->next) {
        if (n->type != XML_ELEMENT_NODE) continue;
        for (xmlAttrPtr a = n->properties; a != NULL; a = a->next) {
            int plain = a->ns == NULL && xmlStrEqual(a->name, BAD_CAST "ID");
            int xmlid = a->ns != NULL && xmlStrEqual(a->name, BAD_CAST "id")
                && xmlStrEqual(a->ns->href, XML_XML_NAMESPACE);
            if (!plain && !xmlid) continue;
            xmlChar *v = xmlNodeListGetString(n->doc, a->children, 1);
            if (v != NULL && xmlStrEqual(v, id)) count++;
            if (v != NULL) xmlFree(v);
        }
        count += gv_count_id(n->children, id);
    }
    return count;
}

/* The one child element with this local name and namespace; NULL when
 * there are none or several. */
static xmlNodePtr gv_only_child(xmlNodePtr parent, const char *name, const char *ns) {
    xmlNodePtr found = NULL;
    for (xmlNodePtr c = parent->children; c != NULL; c = c->next) {
        if (gv_is(c, name, ns)) {
            if (found != NULL) return NULL;
            found = c;
        }
    }
    return found;
}

/* Registers the node's `ID` as the document's only ID for it. */
static int gv_register_id(xmlDocPtr doc, xmlNodePtr node, xmlChar **id_out) {
    xmlAttrPtr attr = xmlHasNsProp(node, BAD_CAST "ID", NULL);
    if (attr == NULL) return GV_ERR_ID;
    xmlChar *id = xmlNodeListGetString(doc, attr->children, 1);
    if (id == NULL || id[0] == 0) {
        if (id != NULL) xmlFree(id);
        return GV_ERR_ID;
    }
    if (gv_count_id(xmlDocGetRootElement(doc), id) != 1) {
        xmlFree(id);
        return GV_ERR_ID;
    }
    xmlAttrPtr existing = xmlGetID(doc, id);
    if (existing != NULL && existing != attr) {
        xmlFree(id);
        return GV_ERR_ID;
    }
    if (existing == NULL && xmlAddID(NULL, doc, id, attr) == NULL) {
        xmlFree(id);
        return GV_ERR_ID;
    }
    *id_out = id;
    return GV_OK;
}

static int gv_enable(xmlSecDSigCtxPtr ctx, int allow_sha1) {
    xmlSecTransformId sig[] = {
        xmlSecTransformExclC14NId, xmlSecTransformExclC14NWithCommentsId,
        xmlSecTransformInclC14NId, xmlSecTransformInclC14NWithCommentsId,
        xmlSecTransformRsaSha256Id, xmlSecTransformRsaSha384Id, xmlSecTransformRsaSha512Id,
        xmlSecTransformEcdsaSha256Id, xmlSecTransformEcdsaSha384Id, xmlSecTransformEcdsaSha512Id,
    };
    xmlSecTransformId ref[] = {
        xmlSecTransformEnvelopedId,
        xmlSecTransformExclC14NId, xmlSecTransformExclC14NWithCommentsId,
        xmlSecTransformInclC14NId, xmlSecTransformInclC14NWithCommentsId,
        xmlSecTransformSha256Id, xmlSecTransformSha384Id, xmlSecTransformSha512Id,
    };
    for (size_t i = 0; i < sizeof(sig) / sizeof(sig[0]); i++)
        if (xmlSecDSigCtxEnableSignatureTransform(ctx, sig[i]) < 0) return GV_ERR_INIT;
    for (size_t i = 0; i < sizeof(ref) / sizeof(ref[0]); i++)
        if (xmlSecDSigCtxEnableReferenceTransform(ctx, ref[i]) < 0) return GV_ERR_INIT;
    if (allow_sha1) {
        if (xmlSecDSigCtxEnableSignatureTransform(ctx, xmlSecTransformRsaSha1Id) < 0) return GV_ERR_INIT;
        if (xmlSecDSigCtxEnableReferenceTransform(ctx, xmlSecTransformSha1Id) < 0) return GV_ERR_INIT;
    }
    return GV_OK;
}

static int gv_copy_out(const xmlSecByte *data, xmlSecSize size, unsigned char **out, int *out_len) {
    unsigned char *copy = malloc(size > 0 ? size : 1);
    if (copy == NULL) return GV_ERR_ALLOC;
    if (size > 0) memcpy(copy, data, size);
    *out = copy;
    *out_len = (int)size;
    return GV_OK;
}

/*
 * Verifies the signature of one node.
 *
 * - xml, xml_len: the document.
 * - child_name, child_ns: NULL to verify the root element; otherwise the
 *   root's one child element with this local name and namespace (more than
 *   one is an error).
 * - cert_der, cert_len: the pinned signing certificate.
 * - allow_sha1: also enable RSA-SHA1 and SHA-1 digests.
 * - out, out_len: on success, the canonical bytes that were digested
 *   (malloc'ed; free with gv_xmlsec_free).
 *
 * Returns GV_OK or an error code.
 */
int gv_xmlsec_verify(const char *xml, int xml_len, const char *child_name, const char *child_ns,
                     const unsigned char *cert_der, int cert_len, int allow_sha1,
                     unsigned char **out, int *out_len) {
    *out = NULL;
    *out_len = 0;
    if (gv_xmlsec_init() != GV_OK) return GV_ERR_INIT;
    int err = GV_OK;
    xmlDocPtr doc = gv_parse(xml, xml_len, &err);
    if (doc == NULL) return err;

    xmlChar *id = NULL;
    xmlSecKeyPtr key = NULL;
    xmlSecDSigCtxPtr ctx = NULL;
    xmlChar *expected_uri = NULL;

    xmlNodePtr target = xmlDocGetRootElement(doc);
    if (child_name != NULL) {
        target = gv_only_child(target, child_name, child_ns);
        if (target == NULL) { err = GV_ERR_STRUCTURE; goto done; }
    }
    xmlNodePtr sig = gv_only_child(target, "Signature", (const char *)DSIG_NS);
    if (sig == NULL) { err = GV_ERR_SIGNATURE; goto done; }
    err = gv_register_id(doc, target, &id);
    if (err != GV_OK) goto done;

    key = xmlSecCryptoAppKeyLoadMemory(cert_der, (xmlSecSize)cert_len, xmlSecKeyDataFormatCertDer, NULL, NULL, NULL);
    if (key == NULL) { err = GV_ERR_KEY; goto done; }

    ctx = xmlSecDSigCtxCreate(NULL);
    if (ctx == NULL) { err = GV_ERR_ALLOC; goto done; }
    ctx->signKey = key;
    key = NULL; /* owned by ctx now */
    ctx->flags |= XMLSEC_DSIG_FLAGS_STORE_SIGNEDINFO_REFERENCES;
    ctx->enabledReferenceUris = xmlSecTransformUriTypeSameDocument;
    err = gv_enable(ctx, allow_sha1);
    if (err != GV_OK) goto done;

    if (xmlSecDSigCtxVerify(ctx, sig) < 0) { err = GV_ERR_SIGNATURE; goto done; }
    if (ctx->status != xmlSecDSigStatusSucceeded) { err = GV_ERR_SIGNATURE; goto done; }

    if (xmlSecPtrListGetSize(&ctx->signedInfoReferences) != 1) { err = GV_ERR_REFERENCE; goto done; }
    xmlSecDSigReferenceCtxPtr ref = (xmlSecDSigReferenceCtxPtr)xmlSecPtrListGetItem(&ctx->signedInfoReferences, 0);
    if (ref == NULL || ref->status != xmlSecDSigStatusSucceeded || ref->uri == NULL) { err = GV_ERR_REFERENCE; goto done; }
    size_t id_len = strlen((const char *)id);
    expected_uri = malloc(id_len + 2);
    if (expected_uri == NULL) { err = GV_ERR_ALLOC; goto done; }
    expected_uri[0] = '#';
    memcpy(expected_uri + 1, id, id_len + 1);
    if (!xmlStrEqual(ref->uri, expected_uri)) { err = GV_ERR_REFERENCE; goto done; }

    xmlSecBufferPtr digested = xmlSecDSigReferenceCtxGetPreDigestBuffer(ref);
    if (digested == NULL) { err = GV_ERR_REFERENCE; goto done; }
    err = gv_copy_out(xmlSecBufferGetData(digested), xmlSecBufferGetSize(digested), out, out_len);

done:
    if (expected_uri != NULL) free(expected_uri);
    if (ctx != NULL) xmlSecDSigCtxDestroy(ctx);
    if (key != NULL) xmlSecKeyDestroy(key);
    if (id != NULL) xmlFree(id);
    xmlFreeDoc(doc);
    return err;
}

/* The first element in document order whose `ID` attribute is `id`. */
static xmlNodePtr gv_find_by_id(xmlNodePtr n, const xmlChar *id) {
    for (; n != NULL; n = n->next) {
        if (n->type != XML_ELEMENT_NODE) continue;
        xmlChar *v = xmlGetNoNsProp(n, BAD_CAST "ID");
        int hit = v != NULL && xmlStrEqual(v, id);
        if (v != NULL) xmlFree(v);
        if (hit) return n;
        xmlNodePtr inner = gv_find_by_id(n->children, id);
        if (inner != NULL) return inner;
    }
    return NULL;
}

/*
 * Signs the element whose `ID` is `id` (tests: a test identity provider).
 *
 * - algorithm: 1 RSA-SHA256, 2 RSA-SHA1 (with a SHA-1 digest),
 *   3 ECDSA-SHA256.
 * - key_pem, cert_pem: the private key (PKCS#8 or traditional PEM) and
 *   its certificate, added as KeyInfo/X509Data.
 * - out, out_len: the signed document (free with gv_xmlsec_free).
 *
 * The Signature is inserted after the node's Issuer child when it has
 * one (the SAML schema order), else as its first child.
 */
int gv_xmlsec_sign(const char *xml, int xml_len, const char *id, int algorithm,
                   const unsigned char *key_pem, int key_len, const unsigned char *cert_pem, int cert_len,
                   unsigned char **out, int *out_len) {
    *out = NULL;
    *out_len = 0;
    if (gv_xmlsec_init() != GV_OK) return GV_ERR_INIT;
    int err = GV_OK;
    xmlDocPtr doc = gv_parse(xml, xml_len, &err);
    if (doc == NULL) return err;
    xmlSecDSigCtxPtr ctx = NULL;
    xmlChar *uri = NULL;
    xmlChar *buf = NULL;

    xmlSecTransformId sig_id, digest_id;
    switch (algorithm) {
    case 1: sig_id = xmlSecTransformRsaSha256Id; digest_id = xmlSecTransformSha256Id; break;
    case 2: sig_id = xmlSecTransformRsaSha1Id; digest_id = xmlSecTransformSha1Id; break;
    case 3: sig_id = xmlSecTransformEcdsaSha256Id; digest_id = xmlSecTransformSha256Id; break;
    default: err = GV_ERR_ALGORITHM; goto done;
    }

    xmlNodePtr target = gv_find_by_id(xmlDocGetRootElement(doc), BAD_CAST id);
    if (target == NULL) { err = GV_ERR_ID; goto done; }
    xmlAttrPtr attr = xmlHasNsProp(target, BAD_CAST "ID", NULL);
    if (xmlGetID(doc, BAD_CAST id) == NULL && xmlAddID(NULL, doc, BAD_CAST id, attr) == NULL) { err = GV_ERR_ID; goto done; }

    xmlNodePtr sig = xmlSecTmplSignatureCreate(doc, xmlSecTransformExclC14NId, sig_id, NULL);
    if (sig == NULL) { err = GV_ERR_ALLOC; goto done; }
    xmlNodePtr issuer = NULL;
    for (xmlNodePtr c = target->children; c != NULL; c = c->next) {
        if (c->type == XML_ELEMENT_NODE && xmlStrEqual(c->name, BAD_CAST "Issuer")) { issuer = c; break; }
    }
    if (issuer != NULL) {
        xmlAddNextSibling(issuer, sig);
    } else if (target->children != NULL) {
        xmlAddPrevSibling(target->children, sig);
    } else {
        xmlAddChild(target, sig);
    }
    size_t id_len = strlen(id);
    uri = malloc(id_len + 2);
    if (uri == NULL) { err = GV_ERR_ALLOC; goto done; }
    uri[0] = '#';
    memcpy(uri + 1, id, id_len + 1);
    xmlNodePtr ref = xmlSecTmplSignatureAddReference(sig, digest_id, NULL, uri, NULL);
    if (ref == NULL) { err = GV_ERR_ALLOC; goto done; }
    if (xmlSecTmplReferenceAddTransform(ref, xmlSecTransformEnvelopedId) == NULL) { err = GV_ERR_ALLOC; goto done; }
    if (xmlSecTmplReferenceAddTransform(ref, xmlSecTransformExclC14NId) == NULL) { err = GV_ERR_ALLOC; goto done; }
    xmlNodePtr key_info = xmlSecTmplSignatureEnsureKeyInfo(sig, NULL);
    if (key_info == NULL || xmlSecTmplKeyInfoAddX509Data(key_info) == NULL) { err = GV_ERR_ALLOC; goto done; }

    ctx = xmlSecDSigCtxCreate(NULL);
    if (ctx == NULL) { err = GV_ERR_ALLOC; goto done; }
    ctx->signKey = xmlSecCryptoAppKeyLoadMemory(key_pem, (xmlSecSize)key_len, xmlSecKeyDataFormatPem, NULL, NULL, NULL);
    if (ctx->signKey == NULL) { err = GV_ERR_KEY; goto done; }
    if (xmlSecCryptoAppKeyCertLoadMemory(ctx->signKey, cert_pem, (xmlSecSize)cert_len, xmlSecKeyDataFormatPem) < 0) {
        err = GV_ERR_KEY;
        goto done;
    }
    if (xmlSecDSigCtxSign(ctx, sig) < 0) { err = GV_ERR_SIGNATURE; goto done; }

    int size = 0;
    xmlDocDumpMemory(doc, &buf, &size);
    if (buf == NULL) { err = GV_ERR_ALLOC; goto done; }
    err = gv_copy_out(buf, (xmlSecSize)size, out, out_len);

done:
    if (buf != NULL) xmlFree(buf);
    if (uri != NULL) free(uri);
    if (ctx != NULL) xmlSecDSigCtxDestroy(ctx);
    xmlFreeDoc(doc);
    return err;
}

void gv_xmlsec_free(unsigned char *p) {
    free(p);
}
