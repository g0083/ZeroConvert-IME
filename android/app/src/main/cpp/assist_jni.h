#pragma once
#include <jni.h>
#include <string>
#include <vector>
void assist_abort();
void assist_close();
long long assist_epoch();
std::string assist_from_java(JNIEnv * env, jstring text);
jstring assist_to_java(JNIEnv * env, const std::string & text);
void assist_load_ggml_backends(const std::string & directory, const std::vector<std::string> & candidates = {});
std::string benchmark_keyboard_repair(jlong handle, const char *payload, unsigned long long timeout);
